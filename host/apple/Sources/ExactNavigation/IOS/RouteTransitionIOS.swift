// @ref LLP 1013.001 D2, D5, D6 — a route's own entrance and exit on UIKit:
// an animator in place of UIKit's push, pop, presentation or dismissal,
// where the route the change adds or removes declares the part. The
// arriving route is its live view, the leaving one the still `freeze` laid
// over it; only the owner moves (`RoutePart`), the other rests in the
// transition's container, and UIKit ignores input to both until the part
// ends. The edge swipe keeps UIKit's interactive pop (D5).
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

/// Plays one part on the route that owns the change, implementing `interruptibleAnimator(using:)`
/// so UIKit keeps `keyboardLayoutGuide` in the window across custom pops (LLP 1123 D7).
final class RouteTransition: NSObject, UIViewControllerAnimatedTransitioning {
    let part: RoutePart
    /// The owner arrives (a push, a presentation) rather than leaves.
    let arriving: Bool
    private var animator: UIViewPropertyAnimator?
    #if os(iOS)
    /// Navigation controllers currently transitioning via `RouteTransition`, so `NavigationPopsIOS.crossFlights`
    /// lets this animator pair, lift, and drive cross-route flights after placing and laying out `to`.
    private static var activeNavs: Set<ObjectIdentifier> = []
    static func owns(_ nav: UINavigationController) -> Bool { activeNavs.remove(ObjectIdentifier(nav)) != nil }
    private let navKey: ObjectIdentifier?
    private let onStart: ((UIViewControllerContextTransitioning, @escaping () -> CGFloat) -> RouteCrossing?)?
    private let onCut: ((UIViewControllerContextTransitioning) -> Void)?
    private var activeCrossing: RouteCrossing?

    init(part: RoutePart, arriving: Bool, nav: UINavigationController? = nil,
         onStart: ((UIViewControllerContextTransitioning, @escaping () -> CGFloat) -> RouteCrossing?)? = nil,
         onCut: ((UIViewControllerContextTransitioning) -> Void)? = nil) {
        self.part = part
        self.arriving = arriving
        self.navKey = nav.map(ObjectIdentifier.init)
        self.onStart = onStart
        self.onCut = onCut
        if let navKey { Self.activeNavs.insert(navKey) }
    }

    deinit {
        if let navKey { Self.activeNavs.remove(navKey) }
        activeCrossing?.finish(false)
    }
    #else
    init(part: RoutePart, arriving: Bool) {
        self.part = part
        self.arriving = arriving
    }
    #endif

    func transitionDuration(using context: UIViewControllerContextTransitioning?) -> TimeInterval {
        part.plays ? part.seconds : 0
    }

    private func placeDestination(in context: UIViewControllerContextTransitioning) {
        let container = context.containerView
        let from = context.view(forKey: .from)
        // A presentation over the full screen leaves the presenting view
        // where it is, and a dismissal's `to` is that view: neither is added.
        if let to = context.view(forKey: .to), let controller = context.viewController(forKey: .to) {
            to.frame = context.finalFrame(for: controller)
            if arriving || from == nil { container.addSubview(to) } else if let from { container.insertSubview(to, belowSubview: from) }
            to.layoutIfNeeded()
        }
    }

    func interruptibleAnimator(using context: UIViewControllerContextTransitioning) -> UIViewImplicitlyAnimating {
        if let animator { return animator }
        let container = context.containerView
        let from = context.view(forKey: .from)
        #if os(iOS)
        if let navKey { Self.activeNavs.remove(navKey) }
        #endif
        // UIViewPropertyAnimator completes on the next frame if its block animates no UIView property
        // (CALayer.add does not count). A 1x1 pass-through view keeps the animator running for the
        // full `part.seconds` so `part.animation()` plays to completion while keeping `interruptibleAnimator`
        // for UIKit's `keyboardLayoutGuide` (LLP 1123 D7).
        let pace = UIView(frame: CGRect(x: 0, y: 0, width: 1, height: 1))
        pace.isUserInteractionEnabled = false
        pace.alpha = 0
        UIView.performWithoutAnimation {
            placeDestination(in: context)
            if part.plays { container.insertSubview(pace, at: 0) }
        }
        let owner = arriving ? context.view(forKey: .to) : from
        let duration = transitionDuration(using: context)
        #if os(iOS)
        var startedAt: CFTimeInterval?
        let progress: () -> CGFloat = { [weak self] in
            guard duration > 0 else { return 1 }
            if let anim = self?.animator, anim.state == .active, !anim.isRunning {
                return min(1, max(0, anim.fractionComplete))
            }
            guard let startedAt else { return 0 }
            let t = min(1, max(0, CGFloat((CACurrentMediaTime() - startedAt) / duration)))
            // Smooth cubic ease-in-out so flights lift off and land softly alongside the route's part.
            return t * t * (3 - 2 * t)
        }
        let crossing = onStart?(context, progress)
        activeCrossing = crossing
        #endif
        let anim = UIViewPropertyAnimator(duration: duration, curve: .linear) { [part] in
            if part.plays { pace.alpha = 1 }
            #if os(iOS)
            startedAt = CACurrentMediaTime()
            crossing?.start()
            #endif
            guard let owner, part.plays else { return }
            owner.layer.add(part.animation(), forKey: Self.key)
        }
        anim.addCompletion { [weak self, weak owner] _ in
            pace.removeFromSuperview()
            owner?.layer.removeAnimation(forKey: Self.key)
            let completed = !context.transitionWasCancelled
            #if os(iOS)
            self?.activeCrossing = nil
            crossing?.finish(completed)
            #endif
            self?.animator = nil
            context.completeTransition(completed)
        }
        animator = anim
        return anim
    }

    func animateTransition(using context: UIViewControllerContextTransitioning) {
        guard part.plays else {
            #if os(iOS)
            if let navKey { Self.activeNavs.remove(navKey) }
            #endif
            UIView.performWithoutAnimation { placeDestination(in: context) }
            #if os(iOS)
            onCut?(context)
            #endif
            context.completeTransition(!context.transitionWasCancelled)
            return
        }
        interruptibleAnimator(using: context).startAnimation()
    }

    private static let key = "exact.route-transition"
}

/// A full-screen route's presentation and dismissal by its parts. UIKit
/// holds a transitioning delegate weakly: its controller keeps this.
final class RoutePresenting: NSObject, UIViewControllerTransitioningDelegate {
    let entrance: RoutePart?, exit: RoutePart?
    #if os(iOS)
    private weak var controller: ModalController?
    #endif

    init?(entrance: RoutePart?, exit: RoutePart?, controller: ModalController? = nil) {
        guard entrance != nil || exit != nil else { return nil }
        self.entrance = entrance
        self.exit = exit
        #if os(iOS)
        self.controller = controller
        #endif
    }

    func animationController(forPresented presented: UIViewController, presenting: UIViewController,
                             source: UIViewController) -> UIViewControllerAnimatedTransitioning? {
        entrance.map { makeTransition(part: $0, arriving: true) }
    }

    func animationController(forDismissed dismissed: UIViewController) -> UIViewControllerAnimatedTransitioning? {
        exit.map { makeTransition(part: $0, arriving: false) }
    }

    private func makeTransition(part: RoutePart, arriving: Bool) -> RouteTransition {
        #if os(iOS)
        let modal = controller
        return RouteTransition(
            part: part,
            arriving: arriving,
            onStart: { [weak modal] context, progress in
                guard let modal, modal.modalPresentationStyle == .overFullScreen,
                      let presenter = modal.host?.presenter,
                      let leaving = context.view(forKey: .from) ?? context.viewController(forKey: .from)?.view,
                      let arrivingView = context.view(forKey: .to) ?? context.viewController(forKey: .to)?.view else { return nil }
                return presenter.flightHost.cross(in: context.containerView, progress: progress, leaving: leaving,
                                                  arriving: arrivingView, zoom: modal.zoomSource,
                                                  picture: arriving ? nil : modal.pixels)
            },
            onCut: { [weak modal] context in
                guard let modal, let presenter = modal.host?.presenter,
                      let arrivingView = context.view(forKey: .to) ?? context.viewController(forKey: .to)?.view else { return }
                let leaving = context.view(forKey: .from) ?? context.viewController(forKey: .from)?.view
                presenter.flightHost.dropHolds(leaving: leaving)
                presenter.flightHost.rehome(inside: arrivingView, clearHolds: false)
            }
        )
        #else
        return RouteTransition(part: part, arriving: arriving)
        #endif
    }
}

extension NavigationHost {
    /// Whether the change from `routes` to `stack` adds or removes a route
    /// whose part plays nothing (`animation: none`, a cut): it is written
    /// without animation, since UIKit's bar does not follow a transition
    /// whose animator ends before UIKit's own work begins.
    func cutsByItsPart(from routes: [UIViewController], to stack: [UIViewController], in nav: UINavigationController) -> Bool {
        if let top = stack.last, !routes.contains(where: { $0 === top }), let route = pushedRoute(top),
           let part = presenter.session?.routePart(route.node, exit: false, size: nav.view.bounds.size) {
            return !part.plays
        }
        if let leaving = routes.last, !stack.contains(where: { $0 === leaving }), let part = pushedRoute(leaving)?.exitPart {
            return !part.plays
        }
        return false
    }

    /// The animator for a push or a pop of one route whose owner declares
    /// the part, or nil for UIKit's own: its push, its pop, and the swipe.
    func routeTransition(_ nav: UINavigationController, operation: UINavigationController.Operation,
                         from: UIViewController, to: UIViewController) -> UIViewControllerAnimatedTransitioning? {
        switch operation {
        case .push:
            guard let route = pushedRoute(to),
                  let part = presenter.session?.routePart(route.node, exit: false, size: nav.view.bounds.size) else { return nil }
            return makeNavTransition(part: part, arriving: true, nav: nav, from: from, to: to)
        case .pop:
            #if os(iOS)
            if nav.interactivePopGestureRecognizer?.state == .began { return nil }
            #endif
            guard let part = pushedRoute(from)?.exitPart else { return nil }
            return makeNavTransition(part: part, arriving: false, nav: nav, from: from, to: to)
        default:
            return nil
        }
    }

    private func makeNavTransition(part: RoutePart, arriving: Bool, nav: UINavigationController,
                                   from: UIViewController, to: UIViewController) -> RouteTransition {
        #if os(iOS)
        let fromRoute = from as? RouteController
        let toRoute = to as? RouteController
        let zoom = (arriving ? toRoute : fromRoute)?.zoomSource
        return RouteTransition(
            part: part,
            arriving: arriving,
            nav: nav,
            onStart: { [weak self, weak fromRoute] context, progress in
                guard let presenter = self?.livePresenter,
                      let leaving = context.view(forKey: .from) ?? context.viewController(forKey: .from)?.view,
                      let arrivingView = context.view(forKey: .to) ?? context.viewController(forKey: .to)?.view else { return nil }
                return presenter.flightHost.cross(in: context.containerView, progress: progress, leaving: leaving,
                                                  arriving: arrivingView, zoom: zoom,
                                                  picture: arriving ? nil : fromRoute?.frozen)
            },
            onCut: { [weak self] context in
                guard let presenter = self?.livePresenter,
                      let arrivingView = context.view(forKey: .to) ?? context.viewController(forKey: .to)?.view else { return }
                let leaving = context.view(forKey: .from) ?? context.viewController(forKey: .from)?.view
                presenter.flightHost.dropHolds(leaving: leaving)
                presenter.flightHost.rehome(inside: arrivingView, clearHolds: false)
            }
        )
        #else
        return RouteTransition(part: part, arriving: arriving)
        #endif
    }

    /// Keep the exit the top route of `routes` declares: the route is gone
    /// from the tree by the time UIKit asks for the pop's animator. A
    /// stack's first route is never popped, but for a split's detail column,
    /// which a collapsed split pops off the list's.
    func keepExit(_ routes: [RouteController], in nav: UINavigationController?) {
        guard let top = routes.last else { return }
        let size = nav?.view.bounds.size ?? top.view.bounds.size
        let pops = routes.count > 1 || (nav != nil && nav === split?.detail)
        top.exitPart = pops ? presenter.session?.routePart(top.node, exit: true, size: size) : nil
    }
}
#endif
