// The session's update on iOS (LLP 1123 D2): what the session view reports in the document's space, which the boxes
// outside every owner read, sampled from the same UIKit values as an owner's update.
#if os(iOS) || os(tvOS)
import UIKit

extension Presenter {
    /// The session's update for the session view `view`, in the document's space as the kernel reads each field.
    ///
    /// The band is how far the session view's unsafe area reaches into the document on each edge (`sessionEdges`);
    /// the margins, how far the view's safe area sets the page's area in from the view's edges where the page is fitted
    /// inside it (`pageMargins`, LLP 1123 D13, "The session's margins"), at most the band's depth there and 0 where the
    /// document covers the view or the keys end the page.
    /// The targets are the chain of the controller holding the session view, its own entry that controller's view, and
    /// the relations beside it, the session view among them; with no controller the chain is empty. The keyboard and
    /// the reserved regions are where a person sees them in the document (`documentRect`), as an owner's are in its
    /// view. No window map is reported: the runner applies the session's map to the keyboard and the regions, where a
    /// person sees them, and to laid-out frames alike, which a scrolled page tells apart, so a map waits for the runner
    /// to take the page's scroll off laid-out frames. The policy is always sent, `resizes-content` where the page names
    /// none, which is UIKit's own behavior. Out of a window there is no keyboard, configuration or regions, and the
    /// chain's targets have no frame; with no controller holding the session view the chain is empty, the session
    /// view still a relation.
    package func sessionUpdate(of view: UIView) -> SessionUpdateWire {
        var update = SessionUpdateWire()
        let safe = viewport.convert(view.bounds.inset(by: view.safeAreaInsets), from: view)
        let page = viewport.bounds.inset(by: pageMargins)
        let whole = viewport.convert(view.bounds, from: view)
        let edges = Self.sessionEdges(page: page, whole: whole, safe: safe, scale: view.traitCollection.displayScale)
        update.band = edges.band
        update.margins = edges.margins
        var responder = view.next
        while let next = responder, !(next is UIViewController) { responder = next.next }
        let controller = responder as? UIViewController
        let targets = OwnerUpdateIOS.targets(controller: controller, view: controller?.viewIfLoaded ?? view, session: view)
        update.chain = targets.chain.map { (OwnerUpdateIOS.wire($0.target), $0.kinds) }
        update.relations = targets.relations.map { ($0.relation, OwnerUpdateIOS.wire($0.target)) }
        let policy: SessionUpdateWire.KeyboardPolicy = switch keyboardPolicy {
        case "resizes-visual": .resizesVisual
        case "overlays-content": .overlaysContent
        default: .resizesContent
        }
        update.keyboardPolicy = policy
        guard let window = view.window else { return update }
        // tvOS's keyboard is a screen of its own, which the document never lies under
        #if os(iOS)
        if let sampler = KeyboardSampleIOS.existing(in: window) {
            update.keyboard = sampler.sample.map { .shown(frame: documentRect($0.frame, from: window), docked: $0.docked) } ?? .dismissed
            update.keyboardTracking = sampler.tracking
        }
        #endif
        if let controller {
            let tabs = sequence(first: controller, next: \.parent).lazy.compactMap { $0 as? UITabBarController }.first
            update.configuration = OwnerUpdateIOS.configuration(of: controller, view: view, tabs: tabs)
        }
        update.regions = ReservedRegions.all(of: view)?.map { documentRegion($0, of: view) }
        update.scrollFacts = sessionScrollFacts(in: view, controller: controller)
        return update
    }

    /// Native insets and guides of mounted box scrollers belonging to `view`'s session space (outside hosted owner blocks).
    private func sessionScrollFacts(in view: UIView, controller: UIViewController?) -> [OwnerUpdateWire.ScrollFact] {
        var facts: [OwnerUpdateWire.ScrollFact] = []
        for id in scrollers {
            guard let node = views[id], let sv = node.scrollView, sv.window === view.window, sv.isDescendant(of: view) else { continue }
            if let owner = ViewPresentation.controller(for: node, layout: true), owner !== controller { continue }
            facts.append(.init(view: id, geometry: OwnerUpdateIOS.scrollGeometry(of: sv)))
        }
        facts.sort { $0.view < $1.view }
        return facts
    }

    /// `region`, as `ReservedRegions.all(of: view)` gives it, where a person sees it in the document, its margins scaled
    /// as its frame is (under the agent's explicit size). The margins are scaled on their own: they can be wider than
    /// the frame, as where Split View clips a division region at the window's edge, and the frame inset by them would be
    /// a rectangle of negative size, which conversion standardizes.
    package func documentRegion(_ region: ReservedRegions.Region, of view: UIView) -> OwnerUpdateWire.Region {
        let frame = region.frame.offsetBy(dx: view.bounds.minX, dy: view.bounds.minY)
        let scale = viewport.convert(CGRect(x: 0, y: 0, width: 1, height: 1), from: view).size, m = region.margins
        let margins = OwnerUpdateWire.Edges(top: m.top * scale.height, right: m.right * scale.width, bottom: m.bottom * scale.height, left: m.left * scale.width)
        return .init(id: region.id, kind: region.kind, frame: documentRect(frame, from: view), margins: margins, active: region.active)
    }

    /// `rect` in `view`'s coordinates (the window's for `nil`) where a person sees it in the document: in the viewport,
    /// less the page's origin, its scroll and margins (`viewportPoints`), scaled as the viewport is.
    package func documentRect(_ rect: CGRect, from view: UIView?) -> CGRect {
        viewportPoints(viewport.convert(rect, from: view))
    }

    /// On each edge the page either covers some unsafe area (band) or fits against the safe edge (margin).
    /// A scaled viewport can put coincident edges a fraction of a pixel apart. Decide once per edge:
    /// the kernel refuses the entire session update if both are positive (LLP 1123 D9, D13).
    package static func sessionEdges(page: CGRect, whole: CGRect, safe: CGRect, scale: CGFloat)
        -> (band: OwnerUpdateWire.Edges, margins: OwnerUpdateWire.Edges) {
        let tolerance = 0.5 / max(1, scale)
        func edge(_ depth: CGFloat, _ inset: CGFloat, _ extent: CGFloat) -> (band: CGFloat, margin: CGFloat) {
            if depth > 0, inset > 0, abs(depth - inset) <= tolerance {
                return (0, min(depth, inset))
            }
            // Something else, such as the keyboard, can end the page inside the safe area. Reach stops there.
            return (min(max(0, inset - depth), max(0, extent)), 0)
        }
        let top = edge(page.minY - whole.minY, safe.minY - whole.minY, page.height)
        let right = edge(whole.maxX - page.maxX, whole.maxX - safe.maxX, page.width)
        let bottom = edge(whole.maxY - page.maxY, whole.maxY - safe.maxY, page.height)
        let left = edge(page.minX - whole.minX, safe.minX - whole.minX, page.width)
        return (.init(top: top.band, right: right.band, bottom: bottom.band, left: left.band),
                .init(top: top.margin, right: right.margin, bottom: bottom.margin, left: left.margin))
    }
}
#endif
