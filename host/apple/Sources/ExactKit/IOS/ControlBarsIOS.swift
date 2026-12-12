// Authored `edge-effect` bar registrations (LLP 1123 D12): registers each authored
// `-exact-safe-area-bar="... edge-effect"` bar's `UIScrollEdgeElementContainerInteraction`
// with the scroller beneath it as resolved by `Kernel::bar_edge_effect`.
#if os(iOS) || os(tvOS)
import UIKit

package enum ControlBars {
    /// Where layout put `node`, before any transform or reach/cover outset.
    package static func laid(_ node: NodeView) -> CGRect {
        let laid = node.laidOutBox
        return CGRect(x: node.center.x - node.bounds.width / 2 - node.bounds.minX + laid.minX,
                      y: node.center.y - node.bounds.height / 2 - node.bounds.minY + laid.minY,
                      width: laid.width, height: laid.height)
    }

    /// Syncs UIKit's scroll-edge interactions for all authored `edge-effect` bars (LLP 1123 D12).
    static func sync(in presenter: Presenter) {
        guard let viewport = presenter.viewport as? Viewport else { return }
        var edges: [ObjectIdentifier: Edge] = [:]
        // A flat bar takes a view to hold the interaction, mounted at once, which it keeps while it is registered
        // (`FlatLeaves.demote`)
        let flat = viewport.authoredBars.keys.filter { presenter.flats.isFlat($0) }
        if !flat.isEmpty {
            for id in flat { presenter.flats.promote(id) }
            presenter.flats.flush()
        }
        for (id, a) in viewport.authoredBars {
            guard let bar = presenter.views[id] else { continue }
            edges[ObjectIdentifier(bar)] = Edge(bar: bar, scrollView: a.scroller.flatMap { presenter.views[$0]?.scrollView }, edge: a.edge)
        }
        register(edges, in: viewport)
    }

    /// Replaces the authored `edge-effect` registrations (LLP 1123 D12), each a bar by id, its physical
    /// edge and the scroller beneath it, `nil` for none, and syncs the bars when outside a batch
    /// (inside a batch, `Presenter.apply` runs `reachPageEdges()` once all frames and scroll views stand).
    package static func setBarEdgeEffects(_ wanted: [(bar: UInt32, edge: UIRectEdge, scroller: UInt32?)], in presenter: Presenter) {
        guard let viewport = presenter.viewport as? Viewport else { return }
        viewport.authoredBars = Dictionary(wanted.map { ($0.bar, (edge: $0.edge, scroller: $0.scroller)) }) { _, last in last }
        if !presenter.applying { presenter.reachPageEdges() }
    }

    struct Edge { let bar: NodeView, scrollView: UIScrollView?, edge: UIRectEdge }

    /// The one writer of the bars' `UIScrollEdgeElementContainerInteraction`s (iOS 26), which UIKit
    /// gives one scroll view: each bar in `edges` holds one with its scroll view on its edge where
    /// both are in one window, and every other bar view loses its own. One that already names them
    /// is kept.
    private static func register(_ edges: [ObjectIdentifier: Edge], in viewport: Viewport) {
        #if os(iOS)
        guard #available(iOS 26.0, *) else { return }
        let drop = { (bar: NodeView) in
            detach(bar)
            viewport.edgeBars[ObjectIdentifier(bar)] = nil
        }
        for (key, held) in viewport.edgeBars where edges[key] == nil {
            viewport.edgeBars[key] = nil
            held.value.map(drop)
        }
        for (key, e) in edges {
            guard let sv = e.scrollView, let window = e.bar.window, sv.window === window else { drop(e.bar); continue }
            let i = (e.bar.edgeInteraction as? UIScrollEdgeElementContainerInteraction) ?? {
                let made = UIScrollEdgeElementContainerInteraction()
                made.scrollView = sv
                made.edge = e.edge
                e.bar.addInteraction(made); e.bar.edgeInteraction = made
                return made
            }()
            if i.scrollView !== sv {
                (i.scrollView as? ScrollView)?.pullingBars[key] = nil
                i.scrollView = sv
            }
            if i.edge != e.edge { i.edge = e.edge }
            let held = viewport.edgeBars[key] ?? Weak(e.bar)
            let titleScroll = titleScroller(for: e)
            (sv as? ScrollView)?.pullingBars[key] = titleScroll == nil ? nil : held
            setPull(titleScroll.map(pull(of:)) ?? 0, on: e.bar)
            viewport.edgeBars[key] = held
        }
        #endif
    }

    /// Runs the reach pass again once `view` moved into or out of a window: a bar holding an interaction, a
    /// bar an authored registration names, or a scroller an edge registration names (`registersEdge`). So
    /// none holds an interaction or an edge across windows, and each comes back with its bar or scroller.
    /// Another scroller's move, as a list's row leaves with its swipe row's scroll view, changes no registration.
    static func moved(_ view: NodeView) {
        #if os(iOS)
        guard let presenter = view.presenter, let viewport = presenter.viewport as? Viewport,
              !viewport.edgesOwed,
              view.extras != nil || view.scroll != nil || !viewport.authoredBars.isEmpty,
              #available(iOS 26.0, *),
              view.edgeInteraction != nil
                || (!viewport.authoredBars.isEmpty && viewport.authoredBars[view.id] != nil)
                || (view.scrollView != nil && presenter.registersEdge(view))
        else { return }
        viewport.edgesOwed = true
        let pass = { [weak presenter] in
            viewport.edgesOwed = false
            presenter?.reachPageEdges()
        }
        if presenter.applying { presenter.afterBatch(pass) } else { DispatchQueue.main.async(execute: pass) }
        #endif
    }

    /// `node` is destroyed, or parked for another node to take its view (`NodeView.forget`, `recycle`).
    static func left(_ node: NodeView) {
        detach(node)
        guard let presenter = node.presenter, let viewport = presenter.viewport as? Viewport else { return }
        viewport.edgeBars[ObjectIdentifier(node)] = nil
    }

    /// Takes `bar`'s scroll edge element interaction away: the next sync gives it one again where it is a bar then.
    static func detach(_ bar: NodeView) {
        guard let i = bar.edgeInteraction as? UIInteraction else { return }
        #if os(iOS)
        if #available(iOS 26.0, *), let edge = i as? UIScrollEdgeElementContainerInteraction {
            (edge.scrollView as? ScrollView)?.pullingBars[ObjectIdentifier(bar)] = nil
            setPull(0, on: bar)
        }
        #endif
        bar.removeInteraction(i)
        bar.edgeInteraction = nil
    }

    #if os(iOS)
    private static func titleScroller(for edge: Edge) -> ScrollView? {
        guard #available(iOS 27.0, *), edge.edge == .top, let scroll = edge.scrollView as? ScrollView,
              let route = ViewPresentation.controller(for: edge.bar, layout: true) as? any RouteSurface,
              route.contentScrollView(for: .top) === scroll,
              route.navigationController?.navigationBar.prefersLargeTitles == true,
              route.navigationItem.largeTitleDisplayMode == .always else { return nil }
        return scroll
    }

    private static func pull(of scroll: ScrollView) -> CGFloat {
        scroll.scrollsItself ? max(0, -scroll.adjustedContentInset.top - scroll.contentOffset.y) : 0
    }
    #endif

    /// UIKit stretches the large title as its scroller pulls past the adjusted top inset. Move the top control bar
    /// through the same displacement from its reserved slot.
    static func scrolled(_ scrollView: UIScrollView) {
        #if os(iOS)
        guard let scroll = scrollView as? ScrollView, !scroll.pullingBars.isEmpty, !NodeView.probingScroll else { return }
        let pull = pull(of: scroll)
        for bar in scroll.pullingBars.values {
            if let view = bar.value { setPull(pull, on: view) }
        }
        #endif
    }

    #if os(iOS)
    private static func setPull(_ pull: CGFloat, on bar: NodeView) {
        guard pull != bar.controlBarPull else { return }
        bar.more.controlBarPull = pull
        bar.applyTransform()
    }
    #endif

    /// A bar, held weakly: a view the pool keeps is cleaned when it is no bar.
    final class Weak { weak var value: NodeView?; init(_ value: NodeView) { self.value = value } }
}

extension Presenter {
    /// Whether an edge registration names scroller `node`, so the edge pass (`reachPageEdges`) reads its scroll
    /// view: an authored bar's, a content owner's as the kernel gives it (`edgeScrollers`), or a route's as its last
    /// edge pass took it or as UIKit holds it. An app's own selection (`setContentScrollView`) stays UIKit's while its
    /// scroller is out of the window, where the route lets it go, and the route takes it back as it returns.
    func registersEdge(_ node: NodeView) -> Bool {
        let id = node.id
        if (viewport as? Viewport)?.authoredBars.values.contains(where: { $0.scroller == id }) == true { return true }
        if owners.edgeScrollers.values.contains(where: { $0.top == id || $0.bottom == id }) { return true }
        let shown = node.scrollView
        return navigation.routeSurfaces.values.contains { route in
            route.collapseScroll === node || route.edgeScroll === node
                || (shown != nil && (route.contentScrollView(for: .top) === shown || route.contentScrollView(for: .bottom) === shown))
        }
    }
}
#endif
