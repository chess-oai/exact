// @ref LLP 1013.004 D1, D3 — shared elements across a route change, alongside
// UIKit's own transition: its push, pop, edge swipe or presentation, not its zoom.
//
// The names each route holds once fly as in-page flights do (FlightsIOS):
// the arriver, live, lifted into a layer in the transition's container, the
// leaver hidden. The progress is the transition's own: a probe view whose
// opacity animates alongside it, read before each Core Animation commit, so a
// flight takes UIKit's curve, follows a swipe's finger and reverses with its
// cancel. The destination is where its slot is drawn in that frame, so a
// flight lands with its page. The flights land in the transition's completion.
#if os(iOS)
import UIKit
import ExactKit

extension Presenter {
    private var holds: [ObjectIdentifier: Hold] {
        get { (flightHost as? BuiltInFlights)?.holds ?? [:] }
        set { (flightHost as? BuiltInFlights)?.holds = newValue }
    }

    func holdFlights(leaving: UIView, arriving: UIView, zoom: String?) {
        guard !DisplayPreferences.reducedMotion, zoom == nil else { return }
        let leavingID = ObjectIdentifier(leaving)
        holds = holds.filter { $0.value.leavingID != leavingID }
        let pairs = Self.routePairs(leaving: named(in: leaving), arriving: named(in: arriving))
        for pair in pairs {
            holds[ObjectIdentifier(pair.from)] = Hold(view: pair.from, to: pair.to, toID: pair.to.id,
                                                      leavingID: leavingID, leaving: leaving,
                                                      source: flightSource(pair.from), lines: pair.from.flightLines,
                                                      picture: pair.to.kind == "image" ? nil : Self.picture(of: pair.from))
        }
        // An unanimated pop takes its route out of the window at once and flies nothing: let its holds go.
        DispatchQueue.main.async { [weak self] in self?.dropHeldFlights(leaving: nil) }
    }

    /// Drop holds belonging to `leaving` (if given) and any holds whose leaving route or view left its window.
    func dropHeldFlights(leaving: UIView?) {
        let target = leaving.map(ObjectIdentifier.init)
        holds = holds.filter { _, hold in
            if let target, hold.leavingID == target { return false }
            return hold.view.window != nil && hold.leaving?.window != nil
        }
    }

    /// The pairs a route change flies: each name `leaving` holds once and
    /// `arriving` holds once (LLP 1013.004 D1), in the order the nodes were made.
    static func routePairs(leaving: [NodeView], arriving: [NodeView]) -> [(from: NodeView, to: NodeView)] {
        func once(_ nodes: [NodeView]) -> [String: NodeView] {
            var seen: [String: NodeView?] = [:]
            for node in nodes { if let name = node.props["sharedElement"], !name.isEmpty { seen[name] = seen[name] == nil ? node : .some(nil) } }
            return seen.compactMapValues { $0 }
        }
        let to = once(arriving)
        return once(leaving).compactMap { name, from in to[name].map { (from, $0) } }.sorted { $0.from.id < $1.from.id }
    }

    /// The named nodes `route` draws: none hidden or transparent up to it, none empty. A route a Close or
    /// Back destroyed keeps only what `holdFlights` held.
    private func named(in route: UIView) -> [NodeView] {
        var candidates: [ObjectIdentifier: NodeView] = [:]
        for node in views.values where node.props["sharedElement"]?.isEmpty == false { candidates[ObjectIdentifier(node)] = node }
        let routeID = ObjectIdentifier(route)
        for held in holds.values where held.leavingID == routeID { candidates[ObjectIdentifier(held.view)] = held.view }
        materializeGrouped(candidates.values, in: route)
        return candidates.values.filter { draws($0, in: route) }
    }

    private func draws(_ node: NodeView, in route: UIView) -> Bool {
        // One flying in its page is its route's where it lands: `liftFlight` hides `slot`,
        // so check the flying node's own visibility and walk ancestors above `slot`.
        if let f = flights[node.id], f.view === node, let slot = f.slot {
            guard slot.isDescendant(of: route), let parent = slot.superview, !node.bounds.isEmpty, !node.isHidden, node.alpha >= 0.01 else { return false }
            return !sequence(first: parent, next: { $0 === route ? nil : $0.superview }).contains {
                $0 !== route && ($0.isHidden || $0.alpha < 0.01)
            }
        }
        guard node.isDescendant(of: route), !node.bounds.isEmpty else { return false }
        return !sequence(first: node, next: { $0 === route ? nil : $0.superview }).contains {
            $0 !== route && ($0.isHidden || $0.alpha < 0.01)
        }
    }

    /// A bitmap of `view` as it shows: a snapshot view goes on following the leaver as its route moves.
    private static func picture(of view: UIView) -> UIView {
        let box = view.bounds
        return UIImageView(image: UIGraphicsImageRenderer(bounds: box).image { _ in view.drawHierarchy(in: box, afterScreenUpdates: false) })
    }

    // The leaver's alpha while it flies: one no batch writes, so any other, 0 included, is the app's.
    private static let hiddenFlightAlpha = CGFloat(Float(1e-6))

    private final class HeldCross {
        let flight: Flight
        let leaver: NodeView
        var alpha: CGFloat
        init(flight: Flight, leaver: NodeView, alpha: CGFloat) {
            self.flight = flight; self.leaver = leaver; self.alpha = alpha
        }
    }

    private static func cutPicture(_ picture: UIView?, rects: [CGRect]) {
        guard let picture, !rects.isEmpty else { return }
        let cut = CAShapeLayer()
        // Their union: a name in another, or two that overlap, leave nothing in between.
        let holes = CGMutablePath()
        for rect in rects where !rect.isNull && !rect.isEmpty {
            holes.addRect(picture.convert(rect, from: nil))
        }
        cut.path = CGPath(rect: picture.bounds, transform: nil).subtracting(holes)
        picture.layer.mask = cut
    }

    private static func probeProgress(_ probe: UIView) -> CGFloat {
        // UIKit drives a transition's linear animation paused, setting its time each frame before this runs;
        // the presentation shows that time only after the frame commits, a frame behind the routes.
        // Before UIKit drives it, the presentation: the start.
        let driven = probe.layer.animationKeys()?.lazy.compactMap { probe.layer.animation(forKey: $0) as? CABasicAnimation }
            .first { $0.keyPath == "opacity" && $0.speed == 0 }
        return min(1, max(0, driven.map { CGFloat($0.timeOffset / max($0.duration, 0.001)) } ?? CGFloat(probe.layer.presentation()?.opacity ?? 0)))
    }

    private static func keepFrontmost(_ layer: UIView?) {
        guard let layer, let parent = layer.superview, parent.subviews.last !== layer else { return }
        parent.bringSubviewToFront(layer)
    }

    /// Pair `leaving` and `arriving` (or consume `holds` from a pop/close commit), hide leavers, and register
    /// cross-route `Flight`s. Does not lift yet — lifting happens once `containerView` holds both routes.
    private func prepareCross(leaving: UIView, arriving: UIView, zoom: String?, keepHoldsWhenEmpty: Bool = false) -> [HeldCross] {
        guard !DisplayPreferences.reducedMotion else { holds = [:]; return [] }
        guard zoom == nil else { dropHeldFlights(leaving: leaving); return [] }
        let leavingID = ObjectIdentifier(leaving)
        let matching = holds.values.filter { $0.leavingID == leavingID }
        // A pop flies the pairs its Back commit held, taken before it ran (LLP 1013.004 D1).
        materializeGrouped(matching.map(\.to), in: arriving)
        let kept = matching.filter { $0.to.id == $0.toID && views[$0.toID] === $0.to && draws($0.to, in: arriving) }
        // When holds were taken for `leaving`, never re-pair against live routes if every held destination is gone.
        let pairs = (!matching.isEmpty
            ? kept.map { (from: $0.view, to: $0.to) }.sorted { $0.from.id < $1.from.id }
            : Self.routePairs(leaving: named(in: leaving), arriving: named(in: arriving)))
            .filter { $0.from.window != nil }
        let sources = Dictionary(uniqueKeysWithValues: matching.map { (ObjectIdentifier($0.view), $0) })
        // Consume only this leaving route's holds (keeping holds for other concurrent dismissals in the same batch).
        if !keepHoldsWhenEmpty || !pairs.isEmpty { dropHeldFlights(leaving: leaving) }
        guard !pairs.isEmpty else { return [] }
        // An in-commit handoff of a name the routes pair yields to the pair: the name flies once (LLP 1013.004 D1).
        for pair in pairs { if let f = flights[pair.to.id] { landFlight(f) } }
        let held = pairs.map {
            HeldCross(flight: Flight(id: $0.to.id, source: sources[ObjectIdentifier($0.from)]?.source ?? flightSource($0.from)),
                      leaver: $0.from, alpha: $0.from.alpha)
        }
        for (h, pair) in zip(held, pairs) {
            h.flight.crossing = true
            flights[h.flight.id] = h.flight
            if pair.to.kind != "image" {
                let heldSource = sources[ObjectIdentifier(h.leaver)]
                h.flight.fade = (heldSource?.picture ?? Self.picture(of: h.leaver), heldSource?.lines ?? h.leaver.flightLines)
            }
        }
        let hidden = Self.hiddenFlightAlpha
        UIView.performWithoutAnimation { for h in held { h.leaver.alpha = hidden } }
        return held
    }

    /// Active in-commit flights crossing the boundary between `leaving` and `arriving` (e.g. a name handed off
    /// in one commit into or out of a presented full-screen route): they must ride in the transition container
    /// above both routes rather than behind the modal on the presenting screen's layer.
    private func inCommitCrossing(leaving: UIView, arriving: UIView, zoom: String?) -> [Flight] {
        guard zoom == nil else { return [] }
        return flights.values.filter { f in
            guard !f.crossing, f.view != nil, let slot = f.slot, slot.isDescendant(of: arriving) else { return false }
            let fromLeaving = f.source.root.map { $0.isDescendant(of: leaving) || $0.window == nil } ?? false
            let outsideArriving = f.container.map { !$0.isDescendant(of: arriving) } ?? true
            return fromLeaving || outsideArriving
        }
    }

    private func startUpdateLink(in host: UIView, owner: NSObject, tick: @escaping () -> Void) -> () -> Void {
        // Each frame after UIKit moves its transition, which it does after the display link's callbacks:
        // read there, the probe is a frame behind the routes. UIUpdateLink delivers ticks only while
        // the view's window belongs to a UIWindowScene; scene-less test windows fall back to FrameClock.
        #if !targetEnvironment(macCatalyst)
        if #available(iOS 18.0, *), host.window?.windowScene != nil {
            let link = UIUpdateLink(view: host)
            link.addAction(to: .beforeCATransactionCommit) { _, _ in tick() }
            link.requiresContinuousUpdates = true
            link.preferredFrameRateRange = FrameClock.full(on: host.window?.screen)
            link.isEnabled = true
            return { link.isEnabled = false }
        }
        #endif
        FrameClock.shared.want(owner, .stage, rate: FrameClock.full(on: host.window?.screen)) { _ in tick() }
        return { FrameClock.shared.drop(owner) }
    }

    private func tickCross(progress p: CGFloat, held: [HeldCross], rehomed: [Flight]) {
        let hidden = Self.hiddenFlightAlpha
        // Hidden each frame: a batch that applies the leaver's style shows it again.
        for h in held where flights[h.flight.id] === h.flight {
            if h.leaver.alpha != hidden { h.alpha = h.leaver.alpha }
            h.leaver.alpha = hidden
            Self.keepFrontmost(h.flight.container)
            h.flight.progress = p
            showFlight(h.flight)
        }
        for f in rehomed where flights[f.id] === f && !f.crossing {
            Self.keepFrontmost(f.container)
            showFlight(f)
        }
        // Text paints where it shows: what flies, as it flies.
        paintVisibleText()
    }

    private func finishCross(held: [HeldCross], rehomed: [Flight]) {
        let hidden = Self.hiddenFlightAlpha
        for h in held {
            if flights[h.flight.id] === h.flight { landFlight(h.flight) }
            // Not `hidden`: a batch set it since the last frame.
            h.leaver.alpha = h.leaver.alpha != hidden ? h.leaver.alpha : h.alpha
        }
        for f in rehomed where flights[f.id] === f && !f.crossing {
            if let slot = f.slot, let home = ViewPresentation.root(of: slot), home.window != nil {
                rehomeFlight(f, in: home)
            }
        }
        paintVisibleText()
    }

    func rehomeFlights(inside view: UIView, clearHolds: Bool) {
        if clearHolds { dropHeldFlights(leaving: nil) }
        for f in Array(flights.values) where !f.crossing && f.view != nil {
            guard let slot = f.slot, slot.isDescendant(of: view),
                  f.container.map({ !$0.isDescendant(of: view) }) ?? true,
                  let home = ViewPresentation.root(of: slot), home.window != nil else { continue }
            rehomeFlight(f, in: home)
        }
    }

    func crossFlights(in container: UIView, progress: @escaping () -> CGFloat, leaving: UIView, arriving: UIView, zoom: String?,
                      picture: UIView? = nil) -> RouteCrossing? {
        let held = prepareCross(leaving: leaving, arriving: arriving, zoom: zoom)
        let rehomed = inCommitCrossing(leaving: leaving, arriving: arriving, zoom: zoom)
        guard !held.isEmpty || !rehomed.isEmpty else { return nil }
        let holeRects = held.map(\.flight.source.rect)
            + rehomed.filter { $0.source.root.map { $0.isDescendant(of: leaving) || $0.window == nil } == true }.map(\.source.rect)
        Self.cutPicture(picture, rects: holeRects)
        UIView.performWithoutAnimation {
            for h in held where self.flights[h.flight.id] === h.flight {
                self.liftFlight(h.flight, in: container)
                Self.keepFrontmost(h.flight.container)
            }
            // One that could not lift shows where it is.
            for h in held where self.flights[h.flight.id] !== h.flight { h.leaver.alpha = h.alpha }
            for f in rehomed where self.flights[f.id] === f && !f.crossing {
                self.rehomeFlight(f, in: container)
            }
        }
        let owner = NSObject()
        var stop: () -> Void = {}
        var finished = false
        let tick = { [weak self] in
            guard let self, !finished else { return }
            self.tickCross(progress: progress(), held: held, rehomed: rehomed)
        }
        return RouteCrossing(
            start: { [weak self, weak container] in
                guard let self, let container, !finished else { return }
                UIView.performWithoutAnimation(tick)
                stop = self.startUpdateLink(in: container, owner: owner, tick: tick)
            },
            finish: { [weak self] _ in
                guard !finished else { return }
                finished = true
                stop()
                self?.finishCross(held: held, rehomed: rehomed)
            }
        )
    }

    func crossFlights(_ coordinator: UIViewControllerTransitionCoordinator, leaving: UIView, arriving: UIView, zoom: String?,
                      picture: UIView? = nil) -> Bool {
        // An unanimated change flies nothing, what it held included. Nor does a zoom: its card moves on its
        // own spring, and follows a drag to dismiss, where neither the coordinator's clock nor public API
        // reads it, so the names stay in their routes and the destination's ride the card, as in a
        // hand-built screen.
        guard !DisplayPreferences.reducedMotion else { holds = [:]; return false }
        guard coordinator.isAnimated, zoom == nil else { dropHeldFlights(leaving: leaving); return false }
        let arrivingUnready = arriving.bounds.isEmpty || views.values.contains {
            $0.props["sharedElement"]?.isEmpty == false && $0.isDescendant(of: arriving) && $0.bounds.isEmpty
        }
        var held = prepareCross(leaving: leaving, arriving: arriving, zoom: zoom, keepHoldsWhenEmpty: arrivingUnready)
        var rehomed = inCommitCrossing(leaving: leaving, arriving: arriving, zoom: zoom)
        let deferredArriving = held.isEmpty && arrivingUnready
        guard !held.isEmpty || !rehomed.isEmpty || deferredArriving else { return false }
        if !held.isEmpty || !rehomed.isEmpty {
            let holeRects = held.map(\.flight.source.rect)
                + rehomed.filter { $0.source.root.map { $0.isDescendant(of: leaving) || $0.window == nil } == true }.map(\.source.rect)
            Self.cutPicture(picture, rects: holeRects)
        }
        // Starts at 0, and the block animates it to 1.
        let probe = UIView(frame: CGRect(x: 0, y: 0, width: 1, height: 1))
        probe.isUserInteractionEnabled = false
        probe.alpha = 0
        let owner = NSObject()
        var stop = { FrameClock.shared.drop(owner) }
        let queued = coordinator.animate(alongsideTransition: { [weak self] context in
            guard let self else { return }
            UIView.performWithoutAnimation {
                if deferredArriving {
                    if arriving.window != nil { arriving.layoutIfNeeded() }
                    held = self.prepareCross(leaving: leaving, arriving: arriving, zoom: zoom)
                    if rehomed.isEmpty { rehomed = self.inCommitCrossing(leaving: leaving, arriving: arriving, zoom: zoom) }
                    let holeRects = held.map(\.flight.source.rect)
                        + rehomed.filter { $0.source.root.map { $0.isDescendant(of: leaving) || $0.window == nil } == true }.map(\.source.rect)
                    Self.cutPicture(picture, rects: holeRects)
                }
                guard !held.isEmpty || !rehomed.isEmpty else { return }
                context.containerView.addSubview(probe)
                for h in held where self.flights[h.flight.id] === h.flight {
                    self.liftFlight(h.flight, in: context.containerView)
                    Self.keepFrontmost(h.flight.container)
                }
                // One that could not lift shows where it is.
                for h in held where self.flights[h.flight.id] !== h.flight { h.leaver.alpha = h.alpha }
                for f in rehomed where self.flights[f.id] === f && !f.crossing {
                    self.rehomeFlight(f, in: context.containerView)
                }
            }
            guard !held.isEmpty || !rehomed.isEmpty else { return }
            probe.alpha = 1
            let tick = { [weak self, weak probe] in
                guard let self, let probe else { return }
                self.tickCross(progress: Self.probeProgress(probe), held: held, rehomed: rehomed)
            }
            UIView.performWithoutAnimation(tick)
            stop = self.startUpdateLink(in: probe, owner: owner, tick: tick)
        }, completion: { [weak self] _ in
            stop()
            probe.removeFromSuperview()
            self?.finishCross(held: held, rehomed: rehomed)
        })
        guard queued else {
            picture?.layer.mask = nil
            for h in held { flights.removeValue(forKey: h.flight.id); h.leaver.alpha = h.alpha }
            return false
        }
        return !held.isEmpty || !rehomed.isEmpty || deferredArriving
    }
}
#endif
