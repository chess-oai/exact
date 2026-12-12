#if os(iOS) || os(tvOS)
import ObjectiveC
import UIKit

#if os(iOS)
/// A search-results owner controller whose live safe-area sample filters top pull stretch
/// the same way `NavigationHost.filterOwnerUpdate` filters a route's (LLP 1123 D9).
package protocol SearchResultsOwnerFilter: UIViewController {
    func filterSearchResultsUpdate(_ update: inout OwnerUpdateIOS, view: UIView)
}
#endif

/// One content owner's update (LLP 1123 D2) as UIKit gives it at one layout pass, sampled
/// from the owner's controller and its view, and its encoding, the kernel's
/// (`OwnerUpdate::encode`), which `exact_host_covers` kind 21 carries. The OS decides every
/// inset, margin and width, each read from UIKit as it gives it; the host derives only the
/// column kind (a split's child), the system minimum's sides from its view's direction, and the
/// segments from the division regions, as the document's are split.
package struct OwnerUpdateIOS: Equatable {
    /// A native view whose raw `safeAreaInsets` a box can read (D9), by an identity the
    /// host gives it once and never reuses.
    package struct Target: Equatable {
        package var id: UInt64
        package var generation: UInt64 = 1
        /// In the view's own coordinates; `nil` while it is out of a window.
        package var insets: UIEdgeInsets?
        /// Its view's bounds converted into its window's coordinates, a bounding rectangle under a transform
        /// (D9), `nil` out of a window; its insets stay in the view's own coordinates.
        package var frame: CGRect?
    }

    /// An entry of the native chain: a controller's view and the kinds it is.
    package struct ChainEntry: Equatable {
        package var target: Target
        package var kinds: UInt8
    }

    /// A relational target (D9), by its index in the kernel's `Relation::ALL`.
    package struct Related: Equatable {
        package var relation: UInt8
        package var target: Target
    }

    /// The margins UIKit gives the owner (D8), each physical.
    package struct Margins: Equatable {
        /// The owner view's `layoutMargins`.
        package var root: UIEdgeInsets
        /// A plain view's own `layoutMargins`, which UIKit gives each view by default.
        package var plain: UIEdgeInsets
        /// The controller's `systemMinimumLayoutMargins`, by the view's direction.
        package var minimum: UIEdgeInsets
        /// The width UIKit keeps text to, before any view's margins clamp it (`ReadableWidthIOS`).
        package var readableWidth: CGFloat
        /// The corners of the owner's window (`WindowCornersIOS`), `nil` before iOS 26.
        package var corners: OwnerUpdateWire.Corners?
    }

    /// The kernel's `Kind::bit`s.
    package enum Kind {
        package static let navigation: UInt8 = 1 << 2
        package static let tab: UInt8 = 1 << 3
        package static let split: UInt8 = 1 << 4
        package static let column: UInt8 = 1 << 5
    }

    /// The kernel's `Relation::ALL` indices this host reports.
    package enum Relation {
        package static let presenter: UInt8 = 0
        package static let session: UInt8 = 1
        package static let root: UInt8 = 2
        package static let window: UInt8 = 3
        package static let tabContent: UInt8 = 4
    }

    /// The owner view's raw `safeAreaInsets`; `nil` while it is out of a window (D3, D9).
    package var band: UIEdgeInsets?
    /// Exact's writes to the owner's controller and their effects, in recorded order (D11).
    package var contributions: [ContributionsIOS.Entry] = []
    /// The owner's containment ancestry, its controller first (D9, "The native chain").
    package var chain: [ChainEntry] = []
    package var relations: [Related] = []
    package var margins: Margins?
    /// What the host knows of the keyboard (D7), the kernel's `KeyboardReport`.
    package var keyboard: KeyboardReport = .unreported

    package enum KeyboardReport: Equatable {
        /// The owner's window has no keyboard sampler, which comes with its first keyboard editor,
        /// or the owner is out of a window.
        case unreported
        case dismissed
        #if os(iOS)
        /// The keyboard in the owner's view, from its origin, and whether it is docked: its window's
        /// sample (`KeyboardSampleIOS`) converted into the view as it is now. tvOS's keyboard is a
        /// screen of its own, which no owner's view holds.
        case shown(KeyboardSampleIOS.Sample)

        package var shown: KeyboardSampleIOS.Sample? {
            if case .shown(let sample) = self { return sample }
            return nil
        }
        #endif
    }
    /// The owner's segments (D16): its active division regions split as the document's
    /// are (`Segments.split`); `nil` where it lies on one.
    var segments: ViewportFold?
    /// UIKit's bar layout region on each edge of the owner's view, top, right, bottom, left (D12,
    /// "Region"): `nil` before iOS 27.1, which has none, and out of a window.
    package var barRegions: [BarRegion?] = [nil, nil, nil, nil]
    /// The owner's chrome (D6), `nil` out of a window.
    package var chrome: Chrome?
    /// The owner view's map into its window from its bounds' origin, where its block's space starts
    /// (D6's `"window"` space): UIKit's conversion of that origin and the points a point right of
    /// and below it, so a sheet UIKit scales back maps scaled; `nil` out of a window.
    package var windowMap: CGAffineTransform?
    /// The owner's configuration's identity (D9, "Moving edges"): whether its navigation bar, toolbar
    /// and tab bar are hidden, whether its title can show large, its size classes, its scene's
    /// orientation and its window's size, which the largest band an `observed-max` reader settles
    /// against is kept for; not a large title's collapse, which moves the band within one. `nil` out
    /// of a window.
    package var configuration: UInt64?
    /// The owner view's reserved regions (D16), from its bounds' origin; `nil` out of a window and
    /// before iOS 27.1.
    package var regions: [ReservedRegions.Region]?
    /// Where a paired search receives in the owner, its results or the route whose list shows while they hide (LLP
    /// 1127.000 D2): the eligible search field's frame from the view's bounds' origin, `.some(nil)` where none is
    /// eligible; `nil` where no paired search receives there. Its band is then the ordinary band.
    package var paired: CGRect??
    /// Whether the owner holds the keyboard's editor, as `Presenter.ownsKeyboard(in:)` finds it (D7).
    package var holdsEditor = false
    /// The owner view's bounds that `keyboard` was converted into (D2, D7).
    package var bounds: CGSize?
    /// `UITrackingLayoutGuide` near/away edge state for this owner's keyboard (D6, D7).
    package var keyboardTracking: OwnerUpdateWire.KeyboardTracking?
    /// Native insets and guides of scrollers inside this owner (D6, D14).
    package var scrollFacts: [OwnerUpdateWire.ScrollFact] = []
    /// Side safe-area depth consumed by native list layouts inside this owner (D9, D14, D15).
    package var consumedBands: [OwnerUpdateWire.ConsumedBand] = []

    /// What the owner's chrome is: its view's vertical bar edge, as the kernel's
    /// `VerticalBarEdge` takes it, `nil` before iOS 27.1; and whether the sidebar of the tab
    /// controller holding it is available, which is not whether it shows, `nil` before iOS 27 and
    /// where no tab controller holds it.
    package struct Chrome: Equatable {
        package var verticalBarEdge: Int?
        package var sidebarAvailable: Bool?
        /// On tvOS the overscan compensation in effect on the owner's screen, as the kernel's `Overscan` takes it (D16).
        package var overscan: Int? = nil
    }

    /// A bar layout region on one edge: how far in from that edge it begins, and how far in from
    /// the two edges beside it it runs, left and right for the top or bottom, top and bottom for a side.
    package struct BarRegion: Equatable {
        package var distance: CGFloat
        package var sides: (CGFloat, CGFloat)
        package static func == (a: Self, b: Self) -> Bool { a.distance == b.distance && a.sides == b.sides }
    }

    /// The update of the owner whose controller is `controller` and whose view is `view` (its
    /// surface), in a session shown by `session`. `controller` manages `view`: for a route shown
    /// in a boot surface, the controller that surface belongs to. Exact's writes to the controller
    /// are applied first, so the band and their effects describe the same native layout (D11); it
    /// is not to be called from a callback those writes raise: each trigger of a sample, D2's
    /// layout, trait, keyboard and hinge triggers among them, reaches it through
    /// `SafeAreaSteps.react`, so one raised during the writes runs after them.
    package static func sample(controller: UIViewController, view: UIView, session: UIView?) -> OwnerUpdateIOS {
        var update = OwnerUpdateIOS()
        // The reactions the ledger's writes raise wait until the band is read, so none runs between
        // measuring the effects and reading what they describe
        SafeAreaSteps.stepping { update = read(controller: controller, view: view, session: session) }
        return update
    }

    private static let plainLayoutMargins: UIEdgeInsets = UIView().layoutMargins

    private static func read(controller: UIViewController, view: UIView, session: UIView?) -> OwnerUpdateIOS {
        var update = OwnerUpdateIOS()
        if let ledger = ContributionsIOS.existing(on: controller) {
            // Assert, in debug builds, that no sample comes from a callback the ledger's writes raise,
            // which would read its effects half measured; a reaction they held reads them settled
            assert(!ledger.writing, "an owner sampled during its ledger's writes")
            ledger.apply()
            update.contributions = ledger.entries
        }
        update.band = view.window == nil ? nil : view.safeAreaInsets
        (update.chain, update.relations) = targets(controller: controller, view: view, session: session)
        let tabs = sequence(first: controller, next: \.parent).lazy.compactMap { $0 as? UITabBarController }.first
        // Out of a window the guides were never laid out: no margins, as there is no band
        guard let window = view.window else { return update }
        let minimum = controller.systemMinimumLayoutMargins
        let rtl = view.effectiveUserInterfaceLayoutDirection == .rightToLeft
        // The root's margins less Exact's contributions, as the band is (D8, D11): UIKit measures them from the safe area,
        // which the contributions move one for one, so they come off as measured, and the result is clamped at 0
        let effect = update.contributions.map(\.effect).reduce(UIEdgeInsets.zero) {
            UIEdgeInsets(top: $0.top + $1.top, left: $0.left + $1.left, bottom: $0.bottom + $1.bottom, right: $0.right + $1.right)
        }
        let given = view.layoutMargins
        let root = UIEdgeInsets(top: max(0, given.top - effect.top), left: max(0, given.left - effect.left),
                                bottom: max(0, given.bottom - effect.bottom), right: max(0, given.right - effect.right))
        update.margins = Margins(
            root: root, plain: Self.plainLayoutMargins,
            minimum: UIEdgeInsets(top: minimum.top, left: rtl ? minimum.trailing : minimum.leading,
                                  bottom: minimum.bottom, right: rtl ? minimum.leading : minimum.trailing),
            readableWidth: ReadableWidthIOS.of(in: session.flatMap { $0.window === window ? $0 : nil } ?? view),
            corners: WindowCornersIOS.corners(for: controller, in: window))
        // The regions are in the view's bounds; the segments and the keyboard are reported from its origin
        let origin = view.bounds.origin
        update.bounds = view.bounds.size
        #if os(iOS)
        if let sampler = KeyboardSampleIOS.existing(in: window) {
            update.keyboard = .dismissed
            update.keyboardTracking = sampler.tracking
            if var keys = sampler.sample {
                keys.frame = view.convert(keys.frame, from: window).offsetBy(dx: -origin.x, dy: -origin.y)
                // An owner the page's viewport scrolls is judged where it lies at the page's scroll offset zero, as
                // a box outside every owner is (LLP 1123 D3, "The session's allocation"), so no scroll moves its keys
                if let page = sequence(first: view.superview, next: { $0?.superview }).lazy.compactMap({ $0 as? Viewport }).first(where: { $0.documentNode == nil }) {
                    let inset = page.adjustedContentInset
                    keys.frame = keys.frame.offsetBy(dx: -page.contentOffset.x - inset.left, dy: -page.contentOffset.y - inset.top)
                }
                update.keyboard = .shown(keys)
            }
        }
        #endif
        let regions = ReservedRegions.all(of: view)
        let active = (regions ?? []).compactMap { $0.kind == 0 && $0.active ? $0.frame : nil }
        let fold = Segments.split(viewport: view.bounds.size, dividers: active)
        update.segments = fold.cols * fold.rows > 1 ? fold : nil
        #if os(iOS)
        if #available(iOS 27.1, *) { update.barRegions = barRegions(of: view) }
        var sidebar: Bool?
        if #available(iOS 27.0, *), let tabs { sidebar = tabs.sidebar.isAvailable }
        update.chrome = Chrome(verticalBarEdge: view.traitCollection.verticalBarEdgeRaw, sidebarAvailable: sidebar)
        #else
        let overscan = view.window?.windowScene?.screen.overscanCompensation.rawValue
        update.chrome = Chrome(verticalBarEdge: nil, sidebarAvailable: nil, overscan: overscan.flatMap { (0...2).contains($0) ? $0 : nil })
        #endif
        let at = view.convert(origin, to: nil)
        let right = view.convert(CGPoint(x: origin.x + 1, y: origin.y), to: nil)
        let below = view.convert(CGPoint(x: origin.x, y: origin.y + 1), to: nil)
        update.windowMap = CGAffineTransform(a: right.x - at.x, b: right.y - at.y, c: below.x - at.x, d: below.y - at.y, tx: at.x, ty: at.y)
        update.configuration = configuration(of: controller, view: view, tabs: tabs)
        update.regions = regions
        #if os(iOS)
        if let filter = controller as? any SearchResultsOwnerFilter {
            filter.filterSearchResultsUpdate(&update, view: view)
        }
        #endif
        return update
    }

    /// The native chain from `controller` up, its own entry `view`, each with its kinds, and the relational targets
    /// beside it (D9): its presenter, the session view, the window's root, the window and the guide of the tab
    /// controller containing it, which clears its tab bar or sidebar. A presented controller's chain ends at it, and
    /// its presenter is a relation: UIKit gives a contained controller its presented ancestor's presenter. With no
    /// controller the chain is empty and the relations are the session view's and `view`'s window's; out of a window
    /// each target is there with no insets or frame.
    static func targets(controller: UIViewController?, view: UIView, session: UIView?) -> (chain: [ChainEntry], relations: [Related]) {
        let ancestors = controller.map { Array(sequence(first: $0, next: \.parent)) } ?? []
        var chain: [ChainEntry] = []
        for c in ancestors {
            var kinds: UInt8 = 0
            if c is UINavigationController { kinds |= Kind.navigation }
            if c is UITabBarController { kinds |= Kind.tab }
            if c is UISplitViewController { kinds |= Kind.split }
            if c.parent is UISplitViewController { kinds |= Kind.column }
            let shown = c === controller ? view : c.viewIfLoaded
            chain.append(ChainEntry(target: target(shown), kinds: kinds))
        }
        let related: [(UInt8, UIView?)] = [
            (Relation.presenter, controller?.presentingViewController?.viewIfLoaded),
            (Relation.session, session),
            (Relation.root, view.window?.rootViewController?.viewIfLoaded),
            (Relation.window, view.window),
        ]
        var relations = related.compactMap { r, v in v.map { Related(relation: r, target: target($0)) } }
        if #available(iOS 26.0, tvOS 26.0, *), let tabs = ancestors.lazy.compactMap({ $0 as? UITabBarController }).first {
            relations.append(Related(relation: Relation.tabContent, target: target(tabs.contentLayoutGuide)))
        }
        return (chain, relations)
    }

    /// The identity of `controller`'s configuration in `view`'s window, from the values UIKit gives it.
    static func configuration(of controller: UIViewController, view: UIView, tabs: UITabBarController?) -> UInt64? {
        guard let window = view.window else { return nil }
        var hasher = Hasher()
        // A navigation controller holding the session view is its own navigation, its top child's item the title's
        let navigation = controller as? UINavigationController ?? controller.navigationController
        let item = ((controller as? UINavigationController)?.topViewController ?? controller).navigationItem
        hasher.combine(navigation?.isNavigationBarHidden)
        #if os(iOS)
        hasher.combine(navigation?.isToolbarHidden)
        hasher.combine(navigation?.navigationBar.prefersLargeTitles)
        hasher.combine(item.largeTitleDisplayMode.rawValue)
        #endif
        hasher.combine(tabs?.tabBar.isHidden)
        // iPadOS's floating tab bar hides through `isTabBarHidden` and leaves `tabBar.isHidden` as it was
        if #available(iOS 18, tvOS 18, *) { hasher.combine(tabs?.isTabBarHidden) }
        let traits = view.traitCollection
        hasher.combine(traits.horizontalSizeClass.rawValue)
        hasher.combine(traits.verticalSizeClass.rawValue)
        #if os(iOS)
        hasher.combine(window.windowScene?.effectiveGeometry.interfaceOrientation.rawValue)
        #endif
        hasher.combine(window.bounds.width)
        hasher.combine(window.bounds.height)
        return UInt64(bitPattern: Int64(hasher.finalize()))
    }

    #if os(iOS)
    /// `view`'s bar layout regions, read after the ledger's writes, so each lies past the owner's own
    /// additional insets and safe-area padding as UIKit places it on the safe area they make (measured
    /// on an iPhone Duo, iOS 27.1). The extent changes only the region's depth, which a bar's slot does
    /// not take from it: UIKit gives a 50- and a 120-point bottom region the same insets.
    @available(iOS 27.1, *)
    package static func barRegions(of view: UIView) -> [BarRegion?] {
        let edges: [UIRectEdge] = [.top, .right, .bottom, .left]
        return edges.map { edge in
            let i = view.edgeInsets(for: .bar(onEdge: edge, extent: 50))
            switch edge {
            case .top: return BarRegion(distance: i.top, sides: (i.left, i.right))
            case .right: return BarRegion(distance: i.right, sides: (i.top, i.bottom))
            case .bottom: return BarRegion(distance: i.bottom, sides: (i.left, i.right))
            default: return BarRegion(distance: i.left, sides: (i.top, i.bottom))
            }
        }
    }
    #endif

    /// `guide` as a target (D9's `tab-content`): its edges' distances from its owning view's
    /// bounds, in that view's coordinates, with that view's frame in its window; unavailable while
    /// that view is out of a window.
    static func target(_ guide: UILayoutGuide) -> Target {
        guard let view = guide.owningView, view.window != nil else { return Target(id: TargetIds.id(of: guide), insets: nil) }
        let (b, g) = (view.bounds, guide.layoutFrame)
        let insets = UIEdgeInsets(top: g.minY - b.minY, left: g.minX - b.minX, bottom: b.maxY - g.maxY, right: b.maxX - g.maxX)
        return Target(id: TargetIds.id(of: guide), insets: insets, frame: view.convert(b, to: nil))
    }

    /// `view` as a target, unavailable while it is out of a window; a window is in itself,
    /// though its `window` is `nil`.
    package static func target(_ view: UIView?) -> Target {
        guard let view else { return Target(id: 0, insets: nil) }
        let attached = view is UIWindow || view.window != nil
        return Target(id: TargetIds.id(of: view), insets: attached ? view.safeAreaInsets : nil,
                      frame: attached ? view.convert(view.bounds, to: nil) : nil)
    }

    /// The kernel's encoding of the update (`OwnerUpdateWire.encode`).
    package func encode() -> Data { wire.encode() }

    /// The update in the form both Apple hosts encode.
    package var wire: OwnerUpdateWire {
        var w = OwnerUpdateWire()
        w.band = band.map(Self.edges)
        w.contributions = contributions.map { .init(node: $0.identity.node, operation: $0.identity.operation.rawValue, effect: Self.edges($0.effect)) }
        w.chain = chain.map { (Self.wire($0.target), $0.kinds) }
        w.relations = relations.map { ($0.relation, Self.wire($0.target)) }
        w.margins = margins.map { .init(root: Self.edges($0.root), plain: Self.edges($0.plain), minimum: Self.edges($0.minimum), readableWidth: $0.readableWidth, corners: $0.corners) }
        switch keyboard {
        case .unreported: w.keyboard = .unreported
        case .dismissed: w.keyboard = .dismissed
        #if os(iOS)
        case .shown(let k): w.keyboard = .shown(frame: k.frame, docked: k.docked)
        #endif
        }
        w.segments = segments.map { .init(cols: UInt8($0.cols), rows: UInt8($0.rows), rects: $0.rects) }
        w.barRegions = barRegions.map { $0.map { .init(distance: $0.distance, start: $0.sides.0, end: $0.sides.1) } }
        w.chrome = chrome.map { .init(verticalBarEdge: $0.verticalBarEdge, sidebarAvailable: $0.sidebarAvailable, overscan: $0.overscan) }
        w.windowMap = windowMap
        w.configuration = configuration
        w.regions = regions?.map { .init(id: $0.id, kind: $0.kind, frame: $0.frame, margins: Self.edges($0.margins), active: $0.active) }
        w.paired = paired
        w.holdsEditor = holdsEditor
        w.bounds = bounds
        w.keyboardTracking = keyboardTracking
        w.scrollFacts = scrollFacts
        w.consumedBands = consumedBands
        return w
    }

    static func edges(_ i: UIEdgeInsets) -> OwnerUpdateWire.Edges { .init(top: i.top, right: i.right, bottom: i.bottom, left: i.left) }
    static func wire(_ t: Target) -> OwnerUpdateWire.Target { .init(id: t.id, generation: t.generation, insets: t.insets.map(edges), frame: t.frame) }
}

extension OwnerUpdateIOS {
    /// A target in the kernel's wire form (`OwnerUpdateWire.encode(target:)`).
    static func encode(target t: Target) -> Data { OwnerUpdateWire.encode(target: wire(t)) }

    /// Native geometry snapshot of one scroll view in its own coordinates (D6, D14).
    package static func scrollGeometry(of scroll: UIScrollView) -> OwnerUpdateWire.ScrollGeometry {
        let frameGuide = scroll.frameLayoutGuide.layoutFrame
        let frame = frameGuide.size == .zero && !scroll.bounds.size.equalTo(.zero)
            ? CGRect(origin: .zero, size: scroll.bounds.size) : frameGuide
        let contentGuide = scroll.contentLayoutGuide.layoutFrame
        let content = contentGuide.size == .zero && !scroll.contentSize.equalTo(.zero)
            ? CGRect(origin: .zero, size: scroll.contentSize) : contentGuide
        return .init(adjustedContentInset: edges(scroll.adjustedContentInset), frameLayoutGuide: frame, contentLayoutGuide: content)
    }

    /// Translate a controller-root `OwnerUpdateIOS` into a scroller's already-inset content space
    /// (for `<dialog>` sheets whose `UIScrollView` clears `inset` via `.always`).
    package mutating func insetContentSpace(
        by inset: UIEdgeInsets,
        size: CGSize,
        insetsMarginsFromSafeArea: Bool
    ) {
        let rawBand = band ?? .zero
        if band != nil { band = .zero }
        if insetsMarginsFromSafeArea, var margins {
            margins.root = UIEdgeInsets(
                top: max(0, margins.root.top - rawBand.top),
                left: max(0, margins.root.left - rawBand.left),
                bottom: max(0, margins.root.bottom - rawBand.bottom),
                right: max(0, margins.root.right - rawBand.right)
            )
            self.margins = margins
        }
        bounds = size
        #if os(iOS)
        if case .shown(var keys) = keyboard {
            keys.frame = keys.frame.offsetBy(dx: -inset.left, dy: -inset.top)
            keyboard = .shown(keys)
        }
        #endif
        if let regions {
            let shifted = regions.map { r in
                ReservedRegions.Region(
                    id: r.id,
                    kind: r.kind,
                    frame: r.frame.offsetBy(dx: -inset.left, dy: -inset.top),
                    margins: r.margins,
                    active: r.active
                )
            }
            self.regions = shifted
            let dividers = shifted.filter { $0.kind == 0 && $0.active }.map(\.frame)
            let fold = Segments.split(viewport: size, dividers: dividers)
            segments = fold.cols * fold.rows > 1 ? fold : nil
        } else {
            segments = nil
        }
        if barRegions.count == 4 {
            let edgeInsets = [inset.top, inset.right, inset.bottom, inset.left]
            let sideInsets: [(CGFloat, CGFloat)] = [
                (inset.left, inset.right),
                (inset.top, inset.bottom),
                (inset.left, inset.right),
                (inset.top, inset.bottom),
            ]
            for i in 0..<4 {
                if let r = barRegions[i] {
                    barRegions[i] = BarRegion(
                        distance: max(0, r.distance - edgeInsets[i]),
                        sides: (max(0, r.sides.0 - sideInsets[i].0), max(0, r.sides.1 - sideInsets[i].1))
                    )
                }
            }
        }
        if let m = windowMap {
            windowMap = CGAffineTransform(
                a: m.a, b: m.b, c: m.c, d: m.d,
                tx: m.a * inset.left + m.c * inset.top + m.tx,
                ty: m.b * inset.left + m.d * inset.top + m.ty
            )
        }
    }
}

/// The width UIKit keeps text to (LLP 1123 D8), read from a hidden view that no margins clamp:
/// wider than any readable width, with no margins of its own and none from the safe area, a
/// subview of a view Exact owns in the owner's window (the session view, else the owner view; a
/// view in no window reads 0), and never the presenter's root. An owner view's own
/// `readableContentGuide` is that width clamped to the owner's margins already, and the width
/// follows the system's text size, not a trait override (LLP 1123's evidence row "Readable
/// width"). It is laid out where UIKit marked it before each read. Whether the guide follows a
/// text size change while the app runs is not measured, the probe's readings having stopped when
/// the size changed; nor is the cost of the layout engine a guide gives its window.
enum ReadableWidthIOS {
    nonisolated(unsafe) private static var key: UInt8 = 0

    private final class Box {
        let view: UIView
        var cached: (traits: TraitKey, width: CGFloat)?
        init(_ view: UIView) { self.view = view }
    }

    private struct TraitKey: Equatable {
        let horizontal: UIUserInterfaceSizeClass
        let category: UIContentSizeCategory
        let legibility: UILegibilityWeight
        let scale: CGFloat
        init(_ t: UITraitCollection) {
            horizontal = t.horizontalSizeClass
            category = t.preferredContentSizeCategory
            legibility = t.legibilityWeight
            scale = t.displayScale
        }
    }

    /// `host`'s measuring view, if one was made.
    static func view(in host: UIView) -> UIView? {
        (objc_getAssociatedObject(host, &key) as? Box).flatMap { $0.view.superview === host ? $0.view : nil }
    }

    /// The width as `host`'s measuring view gives it, cached per trait combination so sampling
    /// avoids running Auto Layout on every scroll or geometry frame.
    static func of(in host: UIView) -> CGFloat {
        let box: Box
        if let held = objc_getAssociatedObject(host, &key) as? Box, held.view.superview === host {
            box = held
        } else {
            let measure = UIView(frame: CGRect(x: 0, y: 0, width: 10_000, height: 10))
            measure.isHidden = true
            measure.isUserInteractionEnabled = false
            measure.insetsLayoutMarginsFromSafeArea = false
            measure.preservesSuperviewLayoutMargins = false
            measure.layoutMargins = .zero
            host.insertSubview(measure, at: 0)
            box = Box(measure)
            objc_setAssociatedObject(host, &key, box, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        }
        guard host.window != nil else {
            box.cached = nil
            box.view.layoutIfNeeded()
            return box.view.readableContentGuide.layoutFrame.width
        }
        let traits = TraitKey(host.traitCollection)
        if let cached = box.cached, cached.traits == traits { return cached.width }
        box.view.layoutIfNeeded()
        let width = box.view.readableContentGuide.layoutFrame.width
        if width > 0 { box.cached = (traits, width) }
        return width
    }
}

#endif
