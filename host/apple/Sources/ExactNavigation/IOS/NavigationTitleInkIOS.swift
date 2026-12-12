#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

/// Item appearances keep an authored title colour and font local to its route.
final class NavigationTitleInk {
    /// The fonts authored typography gives the bar's inline and large titles (the heading's) and its Back title
    /// (the named Back control's); nil where it gives that one none.
    struct Fonts: Equatable {
        var title: UIFont?, large: UIFont?
        #if os(iOS)
        var back: UIFont?
        #endif
    }

    private var saved: [UINavigationBarAppearance?]?
    private var projected: [UINavigationBarAppearance?]?
    #if os(iOS)
    private var written: [UINavigationBarAppearance?]?
    private var customScrollEdge = [false, false]
    #endif
    private var ink: UIColor?
    private var fonts: Fonts?
    private var transparent = false

    #if os(iOS)
    /// UIKit's own title fonts, which a row the author left unsaid keeps: the
    /// inline title's `headline` (17-point semibold at the default size) and
    /// the large title's bold `largeTitle` (34 points), each in `traits`
    /// (Dynamic Type, Bold Text).
    static func platformFonts(_ traits: UITraitCollection) -> (title: UIFont, large: UIFont) {
        let large = UIFont.preferredFont(forTextStyle: .largeTitle, compatibleWith: traits)
        let bold = large.fontDescriptor.withSymbolicTraits(.traitBold).map { UIFont(descriptor: $0, size: 0) } ?? large
        return (UIFont.preferredFont(forTextStyle: .headline, compatibleWith: traits), bold)
    }

    /// What the authored typography gives the bar's titles. The heading's size
    /// is the title's it is shown as: the large title's for a level-1 heading
    /// (its collapsed inline title keeps UIKit's size), else the inline one's.
    /// Nil when neither the heading nor Back gives the bar a font.
    static func fonts(of heading: NodeView?, level: Int, traits: UITraitCollection, back: UIFont? = nil) -> Fonts? {
        // Read on every projection: most headings write none, and are answered before UIKit's fonts are made.
        guard let heading, ["font_family", "font_weight", "font_style", "font_size"].contains(where: heading.wrote) else {
            return back.map { Fonts(back: $0) }
        }
        let platform = platformFonts(traits)
        let fonts = Fonts(title: heading.authoredTitleFont(over: platform.title, sized: level != 1),
                          large: heading.authoredTitleFont(over: platform.large, sized: level == 1), back: back)
        return fonts.title == nil && fonts.large == nil && back == nil ? nil : fonts
    }
    #endif

    private struct DeferredPrepare {
        weak var host: NavigationHost?
        weak var stack: UIViewController?
        let routes: [RouteController]
        let splitDetail: NavigationHost.SplitDetailProjection
        weak var splitListRoot: RouteController?
        let replacesRoutes: Bool
    }

    private(set) var applyingAppearance = false
    private var deferredPrepare: DeferredPrepare?

    func recordDeferredPrepare(host: NavigationHost, stack: UIViewController, routes: [RouteController],
                               splitDetail: NavigationHost.SplitDetailProjection, splitListRoot: RouteController?,
                               replacesRoutes: Bool) {
        let keepPrevRoutes = deferredPrepare?.stack === stack && deferredPrepare?.replacesRoutes == true && !replacesRoutes
        deferredPrepare = DeferredPrepare(
            host: host,
            stack: stack,
            routes: keepPrevRoutes ? (deferredPrepare?.routes ?? routes) : routes,
            splitDetail: splitDetail,
            splitListRoot: splitListRoot,
            replacesRoutes: replacesRoutes || keepPrevRoutes
        )
    }

    private func finishApplyingAppearance() {
        applyingAppearance = false
        guard let deferred = deferredPrepare else { return }
        deferredPrepare = nil
        guard let host = deferred.host, let stack = deferred.stack,
              host.preparePasses[ObjectIdentifier(stack)] == nil,
              host.presenter.session != nil else { return }
        if let nav = stack as? UINavigationController, host.stacks[ObjectIdentifier(nav)] == nil { return }
        let liveRoutes = stack.stackRoutes.compactMap { $0 as? RouteController }
        let replayRoutes = deferred.replacesRoutes ? deferred.routes.filter { !$0.ended } : liveRoutes
        guard !replayRoutes.isEmpty else { return }
        host.prepareRoutes(replayRoutes, in: stack, splitDetail: deferred.splitDetail,
                           splitListRoot: deferred.splitListRoot, replacesRoutes: deferred.replacesRoutes)
    }

    @discardableResult
    func update(_ color: UIColor?, fonts: Fonts? = nil, item: UINavigationItem, bar: UINavigationBar?, transparent: Bool) -> Bool {
        // Re-entry while appearance setters are mid-write defers until the outer write commits
        // (the outer `prepareRoutes` retry or post-apply replay re-applies the latest values).
        if applyingAppearance { return false }
        let current = [item.standardAppearance, item.compactAppearance, item.scrollEdgeAppearance, item.compactScrollEdgeAppearance]
        if color == ink, fonts == self.fonts, transparent == self.transparent, current == projected { return false }
        #if os(iOS)
        let prevTransparent = self.transparent
        if transparent != prevTransparent { customScrollEdge = [false, false] }
        #endif
        ink = color
        self.fonts = fonts
        self.transparent = transparent
        let styled = color != nil || fonts != nil
        if saved == nil, styled || transparent { saved = current }
        #if os(iOS)
        if var merged = saved, let prevProjected = projected, current != prevProjected {
            let standard = bar?.standardAppearance ?? UINavigationBarAppearance()
            let defaults = [standard, bar?.compactAppearance, bar?.scrollEdgeAppearance, bar?.compactScrollEdgeAppearance]
            for i in current.indices where current[i] != prevProjected[i] {
                if current[i] == nil {
                    merged[i] = nil
                } else {
                    let inherited = defaults[i] ?? (i == 3 ? merged[2] ?? defaults[2] ?? merged[1] ?? defaults[1] : nil) ?? merged[0] ?? standard
                    let base = merged[i] ?? inherited
                    let edited = HeaderFamily.nativeEdit(current[i], after: prevProjected[i], base: base, ownFonts: false)
                    if edited != base { merged[i] = edited }
                }
                if i >= 2, prevTransparent, transparent { customScrollEdge[i - 2] = true }
            }
            saved = merged
        }
        #endif
        guard let saved else { return false }
        let next = appearances(saved, color: color, fonts: fonts, bar: bar, transparent: transparent)
        applyingAppearance = true
        apply(next, over: current, to: item, bar: bar)
        projected = next
        if !styled, !transparent {
            self.saved = nil
            #if os(iOS)
            customScrollEdge = [false, false]
            #endif
        }
        finishApplyingAppearance()
        return true
    }

    /// Writes the item's appearances. UIKit can go on drawing an attached Back title in its old font (iOS 27.2; iOS 26.5
    /// under a header's family), so a changed one hides and restores Back, which makes UIKit read the item again,
    /// once any transition of its bar has ended.
    private func apply(_ next: [UINavigationBarAppearance?], over current: [UINavigationBarAppearance?], to item: UINavigationItem, bar: UINavigationBar?) {
        if item.standardAppearance != next[0] { item.standardAppearance = next[0] }
        if item.compactAppearance != next[1] { item.compactAppearance = next[1] }
        if item.scrollEdgeAppearance != next[2] { item.scrollEdgeAppearance = next[2] }
        if item.compactScrollEdgeAppearance != next[3] { item.compactScrollEdgeAppearance = next[3] }
        #if os(iOS)
        let shown = { [weak item, weak bar] in bar?.topItem === item && item?.hidesBackButton == false }
        guard shown(), HeaderFamily.backAttributes.contains(where: { state in
            zip(current, next).contains { $0?[keyPath: state][.font] as? UIFont != $1?[keyPath: state][.font] as? UIFont }
        }) else { return }
        let reread = { [weak item] in
            guard shown() else { return }
            item?.setHidesBackButton(true, animated: false)
            item?.setHidesBackButton(false, animated: false)
        }
        let transition = (bar?.delegate as? UINavigationController)?.transitionCoordinator
        // A transition already completing takes no more blocks.
        if transition?.animate(alongsideTransition: nil, completion: { _ in reread() }) != true { reread() }
        #endif
    }

    private func appearances(_ saved: [UINavigationBarAppearance?], color: UIColor?, fonts: Fonts?,
                             bar: UINavigationBar?, transparent: Bool) -> [UINavigationBarAppearance?] {
        let styled = color != nil || fonts != nil
        let base = bar?.standardAppearance ?? UINavigationBarAppearance()
        func painted(_ appearance: UINavigationBarAppearance?) -> UINavigationBarAppearance? {
            guard styled else { return appearance }
            let copy = (appearance ?? base).copy() as! UINavigationBarAppearance
            if let color { copy.titleTextAttributes[.foregroundColor] = color }
            if let font = fonts?.title { copy.titleTextAttributes[.font] = font }
            #if !os(tvOS)
            if let color { copy.largeTitleTextAttributes[.foregroundColor] = color }
            if let font = fonts?.large { copy.largeTitleTextAttributes[.font] = font }
            #endif
            #if os(iOS)
            if let font = fonts?.back {
                let attrFont = HeaderShape.Item.barAttributeFont(font, traits: bar?.traitCollection ?? .current)
                for path in HeaderFamily.backAttributes { copy[keyPath: path][.font] = attrFont }
            }
            #endif
            return copy
        }
        #if os(iOS)
        let scrollClear = transparent && !customScrollEdge[0]
        let compactScrollClear = transparent && !customScrollEdge[1]
        #else
        let scrollClear = transparent
        let compactScrollClear = transparent
        #endif
        return [
            painted(saved[0]),
            painted(styled ? saved[1] ?? bar?.compactAppearance : saved[1]),
            painted(scrollClear ? NavigationHost.clearScrollEdge : styled ? saved[2] ?? bar?.scrollEdgeAppearance : saved[2]),
            painted(compactScrollClear ? NavigationHost.clearScrollEdge : styled ? saved[3] ?? bar?.compactScrollEdgeAppearance : saved[3])
        ]
    }

    #if os(iOS)
    private(set) var hasHeaderFamily = false

    @discardableResult
    func updateFamily(_ family: HeaderFamily?, shape: HeaderShape?, route: RouteController, bar: UINavigationBar?,
                      color: UIColor?, fonts: Fonts?, transparent: Bool, afterHatch: Bool = false) -> Bool {
        // Re-entry while appearance setters are mid-write defers until the outer write commits.
        if applyingAppearance { return false }
        let item = route.navigationItem
        let current = [item.standardAppearance, item.compactAppearance, item.scrollEdgeAppearance, item.compactScrollEdgeAppearance]
        let standard = bar?.standardAppearance ?? UINavigationBarAppearance()
        let defaults = [standard, bar?.compactAppearance, bar?.scrollEdgeAppearance, bar?.compactScrollEdgeAppearance]
        // The route hatch sees the prepared colours and edges. Its return changes only fonts.
        var next = current
        var saved = self.saved ?? current
        if hasHeaderFamily, let written {
            for i in current.indices where current[i] != written[i] {
                if current[i] == nil {
                    saved[i] = nil
                } else {
                    let inherited = defaults[i] ?? (i == 3 ? saved[2] ?? defaults[2] ?? saved[1] ?? defaults[1] : nil) ?? saved[0] ?? standard
                    let base = saved[i] ?? inherited
                    let edited = HeaderFamily.nativeEdit(current[i], after: written[i], base: base)
                    if edited != base { saved[i] = edited }
                }
            }
            self.saved = saved
        }
        if !afterHatch {
            self.saved = saved
            self.ink = color
            self.fonts = fonts
            if transparent != self.transparent { customScrollEdge = [false, false] }
            self.transparent = transparent
            hasHeaderFamily = family != nil
            next = appearances(saved, color: color, fonts: fonts, bar: bar, transparent: transparent)
        }
        var bases = next
        if let family {
            for i in next.indices {
                guard let base = next[i] ?? defaults[i] else { continue }
                let branded = family.appearance(over: base, fonts: fonts, ownTitle: shape?.heading?.authoredFontFamily != nil,
                                                traits: bar?.traitCollection ?? route.traitCollection)
                if branded != base {
                    bases[i] = base.copy()
                    next[i] = branded
                }
            }
            route.titleView?.applyHeaderFont(family)
        }
        HeaderFamily.applyItems(in: route, shape: shape, family: family)
        var wrote = false
        if next != current {
            wrote = true
            applyingAppearance = true
            apply(next, over: current, to: item, bar: bar)
            if #available(iOS 26, *), bar?.topItem === item, zip(current, next).contains(where: {
                $0?.buttonAppearance != $1?.buttonAppearance || $0?.doneButtonAppearance != $1?.doneButtonAppearance
            }) {
                if let transition = route.transitionCoordinator {
                    transition.animate(alongsideTransition: nil) { [weak bar, weak item] _ in
                        if let item, bar?.topItem === item { HeaderFamily.refreshItems(in: item) }
                    }
                } else {
                    HeaderFamily.refreshItems(in: item)
                }
            }
        }
        // Track the actual item appearances written so unchanged slots continue inheriting live bar changes,
        // and post-hatch resets to nil are not overwritten by stale pre-hatch snapshots.
        projected = bases
        written = family != nil ? next : nil
        if family == nil, color == nil, fonts == nil, !transparent { self.saved = nil }
        if applyingAppearance { finishApplyingAppearance() }
        return wrote
    }
    #endif
}
#endif
