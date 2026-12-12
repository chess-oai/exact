// Shared-element flights on UIKit (LLP 1013.000 D4, D5).
//
// A `flight` op names a view whose shared-element name arrived from
// another. It comes before the batch's destroys, so the leaver is still
// here: where it is shown (window coordinates: its ancestors' transforms,
// scroll offsets and a drag in progress included), its radius and an
// image's fitted rectangle and content clip are captured. When the batch is
// applied, the arriver's place is scrolled into view, then the arriver itself — live,
// not a snapshot — is lifted into a pass-through layer at the top of its
// presentation's root view, leaving an empty slot where it lays out. Each
// frame the host presents the curve's progress; the view is shown at the
// interpolation between the captured rectangle and its slot (re-read every
// frame, so a scroll that settles moves the landing), with its radius and an
// image's crop interpolated too. Any other view flies scaled whole in a clip
// that is the shown box (`FlightScale`). `land` puts it back.
#if os(iOS) || os(tvOS)
import UIKit
import ExactCore
import ExactKit

/// A leaver held for a route change (`BuiltInFlights.holds`), scoped to its leaving route and keeping its
/// destination's id then: the list pool can rebind that view to another row before the transition starts.
struct Hold {
    let view: NodeView, to: NodeView, toID: UInt32
    let leavingID: ObjectIdentifier
    weak var leaving: UIView?
    let source: FlightSource, lines: CGRect, picture: UIView?
}

/// Where a leaver was shown when its name moved on.
struct FlightSource {
    var rect: CGRect // window coordinates
    var radius: CGFloat
    /// The picture and its content clip, as fractions of the leaver's box.
    var placement: FlightImagePlacement?
    var natural: CGSize?
    /// The leaver's decoded image (`FlightLook.stand`), held for the flight.
    package var raster: (any ImageLease)?
    /// The root of the presentation the leaver was in: a flight from an
    /// overlay over the routes into a route flies over that overlay.
    weak var root: UIView?
}

final class Flight {
    let id: UInt32
    let source: FlightSource
    var progress: CGFloat = 0
    weak var view: NodeView?
    /// The parent it was lifted from, where it lands when its slot has left it.
    weak var parent: UIView?
    /// Its empty place in its parent, set with `view` at lift.
    var slot: UIView?
    var container: UIView?
    /// A view that is not an image flies scaled inside this: the shown box,
    /// its radius and its clip (D4.4).
    var clip: UIView?
    var geometry: BatchOp?
    var saved: (interaction: Bool, hidden: Bool, alpha: CGFloat)?
    /// Tree position snapshotted before lifting so nested flights order outer-to-inner (LLP 1156.008.001 A2).
    var ancestorDepth: Int = 0
    var preOrder: [Int] = []
    /// A route change's (LLP 1013.004 D3): its transition lifts it, and a text scales by its lines' width,
    /// not its box's, which can be the row's width at one end and its words' at the other.
    var crossing = false
    /// A route change's picture of the leaver and its `flightLines` in it, which dissolves into the arriver
    /// in the clip (LLP 1013.004 D3 step 4).
    var fade: (view: UIView, content: CGRect)?
    init(id: UInt32, source: FlightSource) { self.id = id; self.source = source }
}

/// The flight layer: draws its flights, takes no touches.
final class FlightLayer: UIView {
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? { nil }
}

/// The built-in flights behind `FlightLink.make`: the presenter's
/// extensions below, over the flights this holds.
final class BuiltInFlights: FlightHosting {
    weak var presenter: Presenter?
    var flights: [UInt32: Flight] = [:]
    /// Leavers of a route the batch destroys, kept for the transition that starts with it (`holdFlights`), with
    /// their pair's destination, where each showed then, its text's lines and its picture: the destroy takes an
    /// image's raster, a text's layout and embedded content.
    var holds: [ObjectIdentifier: Hold] = [:]
    init(_ presenter: Presenter) { self.presenter = presenter }
    var isEmpty: Bool { flights.isEmpty }
    func begin(_ op: BatchOp) { presenter?.beginFlight(op) }
    // A route change's flight took the id from an in-page one, whose animation goes on: the transition lands it.
    func land(_ id: UInt32) { if let f = flights[id], !f.crossing { presenter?.landFlight(f) } }
    func present(_ id: UInt32, _ progress: CGFloat) { if flights[id]?.crossing != true { presenter?.presentFlight(id, progress) } }
    func forget(_ id: UInt32) { presenter?.forgetFlight(id) }
    func batchApplied() { presenter?.flightsBatchApplied() }
    func landInside(_ view: UIView) { presenter?.landFlights(inside: view) }
    func reset() { holds = [:]; presenter?.resetFlights() }
    func isFlying(_ view: NodeView) -> Bool { presenter?.isFlying(view) ?? false }
    func hasFlyingAncestor(_ view: UIView) -> Bool {
        guard !flights.isEmpty else { return false }
        var current: UIView? = view
        while let c = current {
            if flights.values.contains(where: { $0.view === c || $0.clip === c || $0.container === c }) { return true }
            current = c.superview
        }
        return false
    }
    func regridSlots() { presenter?.regridSlots() }
    func slot(of view: NodeView) -> UIView? { flights[view.id].flatMap { $0.view === view ? $0.slot : nil } }
    func flyingChildren(in container: UIView) -> [NodeView] {
        guard !flights.isEmpty else { return [] }
        return flights.values.compactMap { $0.slot?.superview === container ? $0.view : nil }
    }
    func owns(_ view: UIView) -> Bool { flights.values.contains { $0.container === view || $0.slot === view } }
    func frame(_ op: BatchOp) -> Bool { presenter?.flightFrame(op) ?? false }
    func presentOpacity(_ view: NodeView) { presenter?.presentFlightOpacity(view) }
    #if os(iOS)
    func hold(leaving: UIView, arriving: UIView, zoom: String?) {
        presenter?.holdFlights(leaving: leaving, arriving: arriving, zoom: zoom)
    }
    func cross(_ coordinator: UIViewControllerTransitionCoordinator, leaving: UIView, arriving: UIView, zoom: String?, picture: UIView?) -> Bool {
        presenter?.crossFlights(coordinator, leaving: leaving, arriving: arriving, zoom: zoom, picture: picture) ?? false
    }
    func cross(in container: UIView, progress: @escaping () -> CGFloat, leaving: UIView, arriving: UIView, zoom: String?, picture: UIView?) -> RouteCrossing? {
        presenter?.crossFlights(in: container, progress: progress, leaving: leaving, arriving: arriving, zoom: zoom, picture: picture)
    }
    func rehome(inside view: UIView, clearHolds: Bool) {
        presenter?.rehomeFlights(inside: view, clearHolds: clearHolds)
    }
    func dropHolds(leaving: UIView?) {
        presenter?.dropHeldFlights(leaving: leaving)
    }
    #endif
}

extension Presenter {
    /// The flights the built-in host holds.
    var flights: [UInt32: Flight] {
        get { (flightHost as? BuiltInFlights)?.flights ?? [:] }
        set { (flightHost as? BuiltInFlights)?.flights = newValue }
    }

    /// Each flight's slot, where its view lands, from its parent's final
    /// origin: the slot is no node, so no parent's pass reaches it.
    func regridSlots() {
        for f in flights.values {
            guard let slot = f.slot, slot.superview != nil else { continue }
            let rect = f.geometry.map { CGRect(x: $0.x, y: $0.y, width: $0.w, height: $0.h) } ?? f.view?.grid?.layout
            let origin = gridOrigin(above: slot)
            if let rect { slot.frame = PixelGrid.place(rect, in: origin, scale: gridScale(under: origin)).drawn }
        }
    }
}

extension Presenter {
    /// Where the leaver shows, in the window: its model's place, except
    /// under a press still easing on the render server, where the model is
    /// already the press's target and the presentation is what shows.
    static func shownRect(_ view: UIView) -> CGRect {
        let model = view.convert(view.bounds, to: nil)
        guard sequence(first: view, next: \.superview).contains(where: { $0.layer.animation(forKey: "press") != nil }),
              let shown = view.layer.presentation(), let window = view.window?.layer.presentation() else { return model }
        return shown.convert(shown.bounds, to: window)
    }

    /// The `flight` op: capture the leaver, before any destroy.
    func beginFlight(_ op: BatchOp) {
        let id = op.id
        guard let from = (op.payload["from"] as? NSNumber)?.uint32Value,
              let leaver = views[from] ?? leaving[from]?.view, leaver.window != nil else {
            flights[id] = Flight(id: id, source: FlightSource(rect: .null, radius: 0))
            return
        }
        let source = flightSource(leaver)
        if let old = flights[id] { landFlight(old) }
        flights[id] = Flight(id: id, source: source)
    }

    /// Where `leaver` shows now, as a flight starts from it.
    func flightSource(_ leaver: NodeView) -> FlightSource {
        var source = FlightSource(rect: Self.shownRect(leaver), radius: leaver.cornerRadii(in: leaver.bounds).max() ?? 0)
        if let flying = flights.values.first(where: { $0.view === leaver }), let look = leaver.flightLook {
            // A flight interrupted: from where it is now.
            source.placement = FlightImagePlacement(image: look.image, clip: look.contentClip ?? leaver.bounds)
                .fraction(in: leaver.bounds)
            source.natural = flying.source.natural ?? leaver.raster?.image.naturalSize
            source.radius = leaver.layer.cornerRadius
            if let clip = flying.clip {
                // Scaled in its clip: where and how round the clip is shown.
                source.rect = clip.convert(clip.bounds, to: nil)
                source.radius = clip.layer.cornerRadius
            }
            source.raster = leaver.raster ?? look.stand
            // The size of the image the stand draws, with it: after the
            // flying view's own raster landed, that is the replacement's.
            source.natural = source.raster?.image.naturalSize ?? source.natural
        } else if leaver.kind == "image", let natural = leaver.raster?.image.naturalSize {
            source.placement = leaver.flightImagePlacement(natural: natural, in: leaver.bounds)
            source.natural = natural
            source.raster = leaver.raster
        }
        source.root = ViewPresentation.root(of: leaver)
        return source
    }

    /// The `flight` progress the host presents this frame.
    func presentFlight(_ id: UInt32, _ progress: CGFloat) {
        flights[id]?.progress = progress
    }

    /// A `present` op updated `view`'s opacity while it flies: carry that target alpha through
    /// dissolve frames and landing so `showFlight` and `restore` do not clobber it.
    func presentFlightOpacity(_ view: NodeView) {
        guard let f = flights[view.id], f.view === view, f.saved != nil else { return }
        let alpha = view.alpha
        f.saved?.alpha = alpha
        if f.fade != nil {
            let t = min(max((f.progress - 0.2) / 0.4, 0), 1)
            view.alpha = min(1, 2 * t) * alpha
        }
    }

    /// A flying view's frame op waits in its slot until it lands.
    func flightFrame(_ op: BatchOp) -> Bool {
        guard op.op == .frame, let f = flights[op.id], f.view != nil else { return false }
        f.geometry = op
        let rect = CGRect(x: op.x, y: op.y, width: op.w, height: op.h)
        // Layout's new size for what is placed in it while it flies (`layoutBounds`), also when the node
        // was lifted while its modal route was still pending its first block (`grid == nil`).
        let origin = gridOrigin(above: f.slot ?? f.view!)
        let place = PixelGrid.place(rect, in: origin, scale: gridScale(under: origin))
        f.view?.grid = place
        if let slot = f.slot { slot.frame = place.drawn }
        return true
    }

    func isFlying(_ view: NodeView) -> Bool { flights[view.id]?.view === view && view.flightLook != nil }

    private func flightTreeKey(_ view: UIView) -> (depth: Int, path: [Int]) {
        var reversed: [Int] = []
        var current: UIView = view
        while let parent = current.superview {
            reversed.append(parent.subviews.firstIndex(of: current) ?? 0)
            if parent === root || parent is UIWindow { break }
            current = parent
        }
        return (reversed.count, reversed.reversed())
    }

    private static func outerBeforeInner(_ a: Flight, _ b: Flight) -> Bool {
        let ra = a.view?.paintRank ?? 0, rb = b.view?.paintRank ?? 0
        if ra != rb { return ra < rb }
        if a.ancestorDepth != b.ancestorDepth { return a.ancestorDepth < b.ancestorDepth }
        if a.preOrder != b.preOrder { return a.preOrder.lexicographicallyPrecedes(b.preOrder) }
        return a.id < b.id
    }

    private func orderFlightLayer(_ layer: UIView) {
        for f in flights.values.filter({ $0.container === layer }).sorted(by: Self.outerBeforeInner) {
            if let item = f.clip ?? f.view, item.superview === layer {
                layer.bringSubviewToFront(item)
            }
        }
        PaintOrder.changed(layer)
    }

    /// After the batch: snapshot ancestry, lift new flights outer-to-inner,
    /// enforce outer-to-inner z-order in each FlightLayer, then show every flight.
    func flightsBatchApplied() {
        let pending = flights.values.filter { $0.view == nil && $0.slot == nil && !$0.crossing }
        for f in pending {
            if let view = views[f.id] {
                let key = flightTreeKey(view)
                f.ancestorDepth = key.depth
                f.preOrder = key.path
            }
        }
        for f in pending.sorted(by: Self.outerBeforeInner) {
            liftFlight(f)
        }
        var layers: [UIView] = []
        for f in flights.values {
            if let layer = f.container, !layers.contains(where: { $0 === layer }) { layers.append(layer) }
        }
        for layer in layers { orderFlightLayer(layer) }
        for f in flights.values.sorted(by: Self.outerBeforeInner) {
            showFlight(f)
        }
    }

    /// The `land` op, or a flight replaced or destroyed: its view goes back
    /// where it lays out, with the look its style gives it.
    func landFlight(_ f: Flight) {
        flights.removeValue(forKey: f.id)
        defer { f.container.map(Self.dropEmptyLayer) }
        // With no view it never lifted, or its view is gone: only the
        // flight's own views are left.
        guard let view = f.view, let slot = f.slot else {
            assert(f.view == nil, "lifting sets a flight's view and its slot together")
            f.slot?.removeFromSuperview(); f.clip?.removeFromSuperview()
            return
        }
        view.flightLook = nil
        var home = slot.superview
        if let home {
            home.insertSubview(view, aboveSubview: slot)
        } else if view.superview === f.clip || view.superview === f.container {
            // Its slot left its parent, so nothing says where among its
            // siblings it stood: it goes on top of the parent it was lifted
            // from, if the presenter still holds it and that parent is in a
            // window. Either way it leaves the flight layer, which takes no
            // touches (LLP 1156.008.001 A2).
            view.transform = .identity
            view.removeFromSuperview()
            if views[f.id] === view || isLeavingMember(view), let parent = f.parent, parent.window != nil {
                parent.addSubview(view)
                home = parent
            }
        }
        slot.removeFromSuperview()
        f.clip?.removeFromSuperview()
        if home != nil {
            let r = f.geometry.map { CGRect(x: $0.x, y: $0.y, width: $0.w, height: $0.h) } ?? view.grid?.layout ?? slot.frame
            if views[f.id] === view {
                applyGeometry(f.geometry ?? {
                    var op = BatchOp(op: .frame, nodeID: f.id)
                    op.x = r.minX; op.y = r.minY; op.w = r.width; op.h = r.height
                    return op
                }())
            } else {
                // An exiting view has already left `views`: frame the ghost itself (as `FlightsMac` does).
                applyFrame(view, r)
            }
        }
        // At its landed size: a radius CSS reduces to fit is the size's.
        restore(view, f)
        view.applyTransform()
        view.setNeedsLayout()
        if view.kind == "image" { view.applyImageLayer() }
    }

    private func restore(_ view: NodeView, _ f: Flight) {
        // An exit started after lift made the view an inert, accessibility-hidden ghost and owns its alpha.
        if let s = f.saved, !isLeavingMember(view) {
            view.isUserInteractionEnabled = s.interaction
            view.accessibilityElementsHidden = s.hidden
            view.alpha = s.alpha
        }
        // Its clip and corners are its style's as it lands, not as they were
        // at lift. An image flew clipped by its own layer, and a style in
        // flight may have changed its overflow. While it flew, a box pass
        // left its layer's radius to the flight (`applyBoxLayer`), so a style
        // that came or changed in flight (an arriver's first, a cluster's
        // new joint) was never put on it; in a clip, the clip flew rounded,
        // not the view. A gradient sublayer copies the layer's radius when
        // the view displays, so it displays again.
        view.layer.masksToBounds = view.clipsItself
        view.applyBoxLayer()
        view.setNeedsDisplay()
    }

    /// A destroyed arriver's flight ends with it.
    func forgetFlight(_ id: UInt32) {
        guard let f = flights.removeValue(forKey: id) else { return }
        // The look holds the leaver's lease (`stand`): it goes with the flight.
        f.view?.flightLook = nil
        f.view?.removeFromSuperview()
        f.slot?.removeFromSuperview()
        f.clip?.removeFromSuperview()
        f.container.map(Self.dropEmptyLayer)
    }

    /// Flights whose place is inside `view` land now: it is leaving with an
    /// exit, and they leave with it.
    func landFlights(inside view: UIView) {
        for f in flights.values where f.slot.map({ slot in
            sequence(first: slot, next: retirementParent).contains { $0 === view }
        }) == true { landFlight(f) }
    }

    /// A reset ends every flight, its view and layer with it.
    func resetFlights() {
        for f in flights.values {
            f.view?.flightLook = nil
            f.view?.removeFromSuperview(); f.slot?.removeFromSuperview(); f.clip?.removeFromSuperview(); f.container?.removeFromSuperview()
        }
        flights = [:]
    }

    /// `container`: a route change's transition container (LLP 1013.004 D3), else the presentation's root.
    func liftFlight(_ f: Flight, in container: UIView? = nil) {
        // A document root is placed by `roots`, not by a parent: it lands in place.
        guard let view = views[f.id], let parent = view.superview, parent !== root, view.window != nil, !f.source.rect.isNull,
              !DisplayPreferences.reducedMotion else {
            flights.removeValue(forKey: f.id)
            // Not flying (reduced motion, nothing captured): its place still
            // comes into view (D5).
            if let view = views[f.id], view.window != nil { afterBatch { [weak self, weak view] in if let view { self?.scrollIntoView(view) } } }
            return
        }
        let size = view.bounds.size
        let origin = CGPoint(x: view.layer.position.x - view.layer.anchorPoint.x * size.width,
                             y: view.layer.position.y - view.layer.anchorPoint.y * size.height)
        let slot = UIView(frame: CGRect(origin: origin, size: size))
        slot.isUserInteractionEnabled = false
        slot.isHidden = true
        parent.insertSubview(slot, belowSubview: view)
        // Once the batch is done: a virtualized list hears a scroll made
        // inside one as no move of its own (LLP 1013.000 D5). The flight
        // re-reads its slot each frame, so it follows.
        afterBatch { [weak self, weak slot, weak f] in
            guard let self, let slot, let f else { return }
            // A route change's destination is where its route puts it.
            if !f.crossing { self.scrollIntoView(slot) }
            self.showFlight(f)
        }
        guard let own = container ?? ViewPresentation.root(of: parent) else { slot.removeFromSuperview(); flights.removeValue(forKey: f.id); return }
        // The flight goes in B's presentation (D4 step 3), unless A's encloses
        // it: then in A's, so a photo closing from an overlay above the routes
        // into a thumbnail in a route stays above that overlay as it fades,
        // as UIKit's and Signal's zooms keep the image above their backdrops.
        // A flight inside one modal still stays inside it.
        let root = container ?? f.source.root.flatMap { outer in own !== outer && own.isDescendant(of: outer) ? outer : nil } ?? own
        let layer = flightLayer(in: root)
        f.saved = (view.isUserInteractionEnabled, view.storedAccessibilityElementsHidden, view.alpha)
        f.view = view
        f.parent = parent
        f.slot = slot
        f.container = layer
        view.stopPressEase()
        view.transform = .identity
        view.isUserInteractionEnabled = false
        view.accessibilityElementsHidden = true
        if view.kind == "image" {
            layer.addSubview(view)
            view.layer.masksToBounds = true
            view.layer.maskedCorners = [.layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner]
            view.flightLook = FlightLook(image: CGRect(origin: .zero, size: size))
        } else {
            // Its own look, at its own size, scaled in a clip (D4.4).
            let clip = FlightClip(frame: f.source.rect.isNull ? .zero : layer.convert(f.source.rect, from: nil))
            clip.isUserInteractionEnabled = false
            clip.layer.masksToBounds = true
            layer.addSubview(clip)
            clip.addSubview(view)
            if let fade = f.fade { clip.addSubview(fade.view) }
            f.clip = clip
            view.flightLook = FlightLook(image: CGRect(origin: .zero, size: size), scale: 1)
        }
        // Ranked among the flights by its rank, a clip as the view it holds
        // (`PaintOrder`).
        PaintOrder.changed(layer)
    }

    /// Resolve `slot`'s resting destination rectangle in `layer`: when an
    /// ancestor view is itself currently flying inside a moving/scaled
    /// `FlightClip`, remap through that ancestor's resting `slot` instead
    /// (LLP 1156.008.001 A2).
    private func restingRect(of slot: UIView, in layer: UIView) -> CGRect {
        var rect = slot.bounds
        var current: UIView = slot
        for _ in 0..<64 {
            var host: UIView? = current.superview
            var flyingAncestor: Flight?
            while let h = host, h !== layer {
                if let match = flights.values.first(where: { $0.view === h && $0.slot != nil }) {
                    flyingAncestor = match
                    break
                }
                host = h.superview
            }
            guard let match = flyingAncestor, let ancestorView = match.view, let ancestorSlot = match.slot else {
                return current.convert(rect, to: layer)
            }
            rect = current.convert(rect, to: ancestorView)
            current = ancestorSlot
        }
        return current.convert(rect, to: layer)
    }

    func showFlight(_ f: Flight) {
        guard let view = f.view, let slot = f.slot, let layer = f.container else { return }
        let p = f.progress
        let from = layer.convert(f.source.rect, from: nil)
        var to = restingRect(of: slot, in: layer)
        // A route change's lands where its route is drawn now, which UIKit is still sliding, so it reaches its
        // place with the page and never shows past the page's edge.
        if f.crossing, let s = slot.layer.presentation(), !s.bounds.isEmpty, let l = layer.layer.presentation() { to = s.convert(s.bounds, to: l) }
        func mix(_ a: CGFloat, _ b: CGFloat) -> CGFloat { a + (b - a) * p }
        let shown = CGRect(x: mix(from.minX, to.minX), y: mix(from.minY, to.minY),
                           width: max(0, mix(from.width, to.width)), height: max(0, mix(from.height, to.height)))
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if let clip = f.clip {
            // Scaled whole at its own layout, the slot's size, in a clip that
            // is the shown box; the radius is the clip's, in the shown box's
            // units, as the leaver's was captured (D4.4).
            let layout = slot.bounds.size
            let s = FlightScale.of(shown: shown.size, layout: layout) ?? 1
            let ratio = to.width / max(layout.width, 1)
            clip.frame = shown
            clip.layer.cornerRadius = mix(f.source.radius, (view.cornerRadii(in: CGRect(origin: .zero, size: layout)).max() ?? 0) * ratio)
            view.bounds = CGRect(origin: .zero, size: layout)
            // The flying view takes its scale as its look, which `applyTransform` makes its whole transform.
            func place(_ v: UIView, scale: CGFloat, at origin: CGPoint) {
                let a = v.layer.anchorPoint
                v.layer.position = CGPoint(x: origin.x + a.x * v.bounds.width * scale, y: origin.y + a.y * v.bounds.height * scale)
                guard v === view else { v.transform = CGAffineTransform(scaleX: scale, y: scale); return }
                view.flightLook = FlightLook(image: CGRect(origin: .zero, size: layout), scale: scale)
                view.applyTransform()
            }
            guard let fade = f.fade else {
                place(view, scale: s, at: .zero)
                CATransaction.commit()
                return
            }
            let size = fade.view.bounds.size
            if view.kind == "text" {
                // Each end's text scaled so its lines are as wide as the other's, where its alignment puts them,
                // and centred on them, as Compose's scaleToBounds scales a text: the same words land on each
                // other, only their weight differing.
                let mine = view.flightLines, r = from.width / max(size.width, 1)
                let c = CGRect(x: mix(from.minX + fade.content.minX * r, to.minX + mine.minX * ratio),
                               y: mix(from.minY + fade.content.midY * r, to.minY + mine.midY * ratio),
                               width: mix(fade.content.width * r, mine.width * ratio), height: 0)
                let sa = c.width / max(mine.width, 1), sf = c.width / max(fade.content.width, 1)
                place(view, scale: sa, at: CGPoint(x: c.minX - shown.minX - mine.minX * sa, y: c.minY - shown.minY - mine.midY * sa))
                place(fade.view, scale: sf, at: CGPoint(x: c.minX - shown.minX - fade.content.minX * sf, y: c.minY - shown.minY - fade.content.midY * sf))
            } else {
                place(view, scale: s, at: .zero)
                place(fade.view, scale: FlightScale.of(shown: shown.size, layout: size) ?? 1, at: .zero)
            }
            // Early in the flight, each end at full strength half that time, as the Android reader dissolves,
            // so content alike at both ends does not dim.
            let t = min(max((p - 0.2) / 0.4, 0), 1)
            fade.view.alpha = min(1, 2 * (1 - t))
            view.alpha = min(1, 2 * t) * (f.saved?.alpha ?? 1)
            CATransaction.commit()
            return
        }
        view.transform = .identity
        view.frame = shown
        view.layer.cornerRadius = mix(f.source.radius, view.cornerRadii(in: CGRect(origin: .zero, size: to.size)).max() ?? 0)
        if view.kind == "image" {
            let natural = view.raster?.image.naturalSize ?? f.source.raster?.image.naturalSize ?? f.source.natural ?? .zero
            let end = view.flightImagePlacement(natural: natural, in: slot.bounds)
            let start = f.source.placement ?? end
            view.flightLook = FlightLook(image: Self.flightImage(from: from.size, fit: start.image, to: to.size, fit: end.image, progress: p),
                                         contentClip: Self.flightImage(from: from.size, fit: start.clip, to: to.size, fit: end.clip, progress: p),
                                         stand: view.raster == nil ? f.source.raster : nil)
            view.applyImageLayer()
        } else {
            view.flightLook = FlightLook(image: CGRect(origin: .zero, size: shown.size))
        }
        CATransaction.commit()
    }

    /// Every scroller between the slot and its presentation scrolls it into
    /// view by `scrollIntoView`'s `nearest` (CSSOM View), innermost first,
    /// at once (LLP 1013.000 D5).
    private func scrollIntoView(_ slot: UIView) {
        let root = ViewPresentation.root(of: slot)
        var ancestor = slot.superview
        while let current = ancestor {
            if let sv = current as? UIScrollView, sv.isScrollEnabled || sv === viewport {
                let r = sv.convert(slot.bounds, from: slot)
                let inset = sv.adjustedContentInset
                let visible = sv.pageBounds.inset(by: inset)
                let dx = IntoView.aligned("nearest", target: r.minX, r.maxX, port: visible.minX, size: visible.width) - visible.minX
                let dy = IntoView.aligned("nearest", target: r.minY, r.maxY, port: visible.minY, size: visible.height) - visible.minY
                if abs(dx) > 0.5 || abs(dy) > 0.5 {
                    var offset = sv.contentOffset
                    if abs(dx) > 0.5 {
                        offset.x = min(max(offset.x + dx, -inset.left), max(-inset.left, sv.contentSize.width - sv.bounds.width + inset.right))
                    }
                    if abs(dy) > 0.5 {
                        offset.y = min(max(offset.y + dy, -inset.top), max(-inset.top, sv.contentSize.height - sv.bounds.height + inset.bottom))
                    }
                    let target = PixelGrid.offset(offset, in: sv)
                    if !PixelGrid.same(sv.contentOffset, target, in: sv) {
                        ScrollView.writingOffset { sv.setContentOffset(target, animated: false) }
                    }
                }
            }
            if current === root { break }
            ancestor = current.superview
        }
    }

    private static func dropEmptyLayer(_ layer: UIView) {
        if layer.subviews.isEmpty { layer.removeFromSuperview() }
    }

    /// Return (or create) the frontmost `FlightLayer` in `root`.
    func flightLayer(in root: UIView) -> FlightLayer {
        if let existing = root.subviews.last as? FlightLayer { return existing }
        if let existing = root.subviews.first(where: { $0 is FlightLayer }) as? FlightLayer {
            root.bringSubviewToFront(existing)
            return existing
        }
        let layer = FlightLayer(frame: root.bounds)
        layer.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        root.addSubview(layer)
        // Above every ranked sibling, as a transition snapshot is: a
        // route's document plane sits at rank ½ (LLP 1083.000 D4), and a
        // flight layer left at depth 0 drew under it, so a flight landing
        // in a route was never seen.
        layer.setPaintForeground()
        return layer
    }

    /// Move an already-lifted flight into the frontmost `FlightLayer` of `root`
    /// so it stays above a presented route or transition container while flying.
    func rehomeFlight(_ f: Flight, in root: UIView) {
        guard let item = f.clip ?? f.view, f.slot != nil else { return }
        let layer = flightLayer(in: root)
        if f.container !== layer {
            let old = f.container
            layer.addSubview(item)
            f.container = layer
            old.map(Self.dropEmptyLayer)
            orderFlightLayer(layer)
        } else if root.subviews.last !== layer {
            root.bringSubviewToFront(layer)
        }
        showFlight(f)
    }

    /// Where a flying image is drawn in its shown box, at `progress`: the
    /// image moves in points from where A drew it (`fit` of A's box) to where
    /// B draws it (`fit` of B's), as UIKit's zoom moves it, so its offset in
    /// the box and its size are each a mix of the two ends' own. A mix of the
    /// two fractions times the mixed box is not linear: a cover thumbnail
    /// opening into a contain photo grew 25% taller than either end.
    static func flightImage(from: CGSize, fit start: CGRect, to: CGSize, fit end: CGRect, progress p: CGFloat) -> CGRect {
        func mix(_ a: CGFloat, _ b: CGFloat) -> CGFloat { a + (b - a) * p }
        return CGRect(x: mix(start.minX * from.width, end.minX * to.width), y: mix(start.minY * from.height, end.minY * to.height),
                      width: mix(start.width * from.width, end.width * to.width), height: mix(start.height * from.height, end.height * to.height))
    }
}

extension NodeView {
    /// Where a text's lines are laid out in it, from the leftmost line's start to the rightmost's end, as its
    /// alignment puts them; another view's content box.
    var flightLines: CGRect {
        let box = paragraphBox()
        guard kind == "text", let p = paragraphLayout(), !p.lines.isEmpty else { return contentBox() }
        let align = paragraphSpec().align
        let spans = p.lines.indices.map { i -> (CGFloat, CGFloat) in
            let x = box.minX + p.origin(i, align: align, width: box.width)
            return (x, x + CGFloat(CTLineGetTypographicBounds(p.lines[i], nil, nil, nil)) - CGFloat(CTLineGetTrailingWhitespaceWidth(p.lines[i])))
        }
        let lo = spans.map(\.0).min() ?? box.minX, hi = spans.map(\.1).max() ?? box.maxX
        return CGRect(x: lo, y: box.minY, width: hi - lo, height: p.height)
    }
}
#endif
