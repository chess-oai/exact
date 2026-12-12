// Shared-element flights on AppKit (LLP 1013.000 D4, D5): as on UIKit
// (`FlightsIOS.swift`), in the window's content view. The leaver is captured
// before the batch's destroys; once it is applied the arriver's place is
// scrolled into view, the live arriver is lifted into a pass-through layer
// over the content, shown each frame between the captured rectangle and its
// slot (re-read every frame), with its radius and an image's crop
// interpolated (any other view scaled whole in a clip that is the shown box,
// `FlightScale`), and put back at `land`.
#if os(macOS)
import AppKit
import ExactKit

/// Where a leaver was shown when its name moved on.
struct FlightSource {
    var rect: NSRect // the window's content view coordinates
    var radius: CGFloat
    /// The picture and its content clip, as fractions of the leaver's box.
    var placement: FlightImagePlacement?
    var natural: CGSize?
    /// The leaver's decoded image (`FlightLook.stand`), held for the flight.
    package var raster: (any ImageLease)?
}

final class Flight {
    let id: UInt32
    let source: FlightSource
    var progress: CGFloat = 0
    weak var view: NodeView?
    /// The parent it was lifted from, where it lands when its slot has left it.
    weak var parent: NSView?
    /// Its empty place in its parent, set with `view` at lift, where the
    /// flight flies to: the view's frame at lift, then each frame op's.
    var slot: NSView?
    var container: NSView?
    /// A view that is not an image flies scaled inside this: the shown box,
    /// its radius and its clip (D4.4).
    var clip: NSView?
    /// Tree position snapshotted before lifting so nested flights order outer-to-inner (LLP 1156.008.001 A2).
    var ancestorDepth: Int = 0
    var preOrder: [Int] = []
    init(id: UInt32, source: FlightSource) { self.id = id; self.source = source }
}

/// The flight layer: draws its flights, takes no clicks.
final class FlightLayer: NSView {
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

/// The built-in flights behind `FlightLink.make`: the presenter's
/// extensions below, over the flights this holds.
final class BuiltInFlights: FlightHosting {
    weak var presenter: Presenter?
    var flights: [UInt32: Flight] = [:]
    init(_ presenter: Presenter) { self.presenter = presenter }
    var isEmpty: Bool { flights.isEmpty }
    func begin(_ op: BatchOp) { presenter?.beginFlight(op) }
    func land(_ id: UInt32) { if let f = flights[id] { presenter?.landFlight(f) } }
    func present(_ id: UInt32, _ progress: CGFloat) { presenter?.presentFlight(id, progress) }
    func forget(_ id: UInt32) { presenter?.forgetFlight(id) }
    func batchApplied() { presenter?.flightsBatchApplied() }
    func landInside(_ view: NSView) { presenter?.landFlights(inside: view) }
    func reset() { presenter?.resetFlights() }
    func isFlying(_ view: NodeView) -> Bool { presenter?.isFlying(view) ?? false }
    func hasFlyingAncestor(_ view: NSView) -> Bool {
        guard !flights.isEmpty else { return false }
        var current: NSView? = view
        while let c = current {
            if flights.values.contains(where: { $0.view === c || $0.clip === c || $0.container === c }) { return true }
            current = c.superview
        }
        return false
    }
    func regridSlots() { presenter?.regridSlots() }
    func slot(of view: NodeView) -> NSView? { flights[view.id].flatMap { $0.view === view ? $0.slot : nil } }
    func flyingChildren(in container: NSView) -> [NodeView] {
        guard !flights.isEmpty else { return [] }
        return flights.values.compactMap { $0.slot?.superview === container ? $0.view : nil }
    }
    func owns(_ view: NSView) -> Bool { flights.values.contains { $0.container === view || $0.slot === view } }
    func frame(_ id: UInt32, _ frame: NSRect) -> Bool { presenter?.flightFrame(id, frame) ?? false }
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
            guard let view = f.view, let slot = f.slot, slot.superview != nil, let layout = view.grid?.layout else { continue }
            let origin = gridOrigin(above: slot)
            let place = PixelGrid.place(layout, in: origin, scale: gridScale(under: origin))
            view.grid = place
            _ = flightFrame(view.id, view.frameInScrollDocument(place.drawn))
        }
    }
}

extension Presenter {
    func beginFlight(_ op: BatchOp) {
        let id = op.id
        guard let from = (op.payload["from"] as? NSNumber)?.uint32Value,
              let leaver = views[from] ?? leaving[from]?.view, let content = leaver.window?.contentView else {
            flights[id] = Flight(id: id, source: FlightSource(rect: .null, radius: 0))
            return
        }
        // Through the layers: AppKit's own conversion ignores the layer
        // transforms a drag or a scale presents.
        let shown = leaver.layer.flatMap { l in content.layer.map { l.convert(l.bounds, to: $0) } } ?? leaver.convert(leaver.bounds, to: content)
        var source = FlightSource(rect: shown, radius: leaver.cornerRadii(in: leaver.bounds).max() ?? 0)
        if let flying = flights.values.first(where: { $0.view === leaver }), let look = leaver.flightLook {
            source.placement = FlightImagePlacement(image: look.image, clip: look.contentClip ?? leaver.bounds)
                .fraction(in: leaver.bounds)
            source.natural = flying.source.natural ?? leaver.raster?.image.naturalSize
            source.radius = leaver.layer?.cornerRadius ?? 0
            if let clip = flying.clip {
                // Scaled in its clip: where and how round the clip is shown.
                // The clip itself is unscaled, so AppKit's own conversion is
                // right (the content view may have no layer to convert to).
                source.rect = clip.convert(clip.bounds, to: content)
                source.radius = clip.layer?.cornerRadius ?? 0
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
        if let old = flights[id] { landFlight(old) }
        flights[id] = Flight(id: id, source: source)
    }

    func presentFlight(_ id: UInt32, _ progress: CGFloat) {
        flights[id]?.progress = progress
    }

    /// A flying view's frame op waits in its slot until it lands.
    func flightFrame(_ id: UInt32, _ frame: NSRect) -> Bool {
        guard let f = flights[id], f.view != nil, let slot = f.slot else { return false }
        slot.frame = frame
        return true
    }

    func isFlying(_ view: NodeView) -> Bool { flights[view.id]?.view === view && view.flightLook != nil }

    private func flightTreeKey(_ view: NSView) -> (depth: Int, path: [Int]) {
        var reversed: [Int] = []
        var current: NSView = view
        while let parent = current.superview {
            reversed.append(parent.subviews.firstIndex(of: current) ?? 0)
            if parent === root || parent === view.window?.contentView { break }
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

    private func orderFlightLayer(_ layer: NSView) {
        let ordered = flights.values.filter { $0.container === layer }.sorted(by: Self.outerBeforeInner)
            .compactMap { $0.clip ?? $0.view }.filter { $0.superview === layer }
        for item in ordered {
            item.removeFromSuperview()
            layer.addSubview(item)
        }
        PaintOrder.changed(layer)
    }

    func flightsBatchApplied() {
        let pending = flights.values.filter { $0.view == nil && $0.slot == nil }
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
        var layers: [NSView] = []
        for f in flights.values {
            if let layer = f.container, !layers.contains(where: { $0 === layer }) { layers.append(layer) }
        }
        for layer in layers { orderFlightLayer(layer) }
        for f in flights.values.sorted(by: Self.outerBeforeInner) {
            showFlight(f)
        }
    }

    /// Ends a flight: its view goes back where it lays out, with the look
    /// its style gives it.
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
            view.removeFromSuperview()
            home.addSubview(view, positioned: .above, relativeTo: slot)
        } else if view.superview === f.clip || view.superview === f.container {
            // Its slot left its parent, so nothing says where among its
            // siblings it stood: it goes on top of the parent it was lifted
            // from, if the presenter still holds it and that parent is in a
            // window. Either way it leaves the flight layer, which takes no
            // clicks (LLP 1156.008.001 A2).
            view.removeFromSuperview()
            if views[f.id] === view, let parent = f.parent, parent.window != nil {
                parent.addSubview(view)
                home = parent
            }
        }
        slot.removeFromSuperview()
        f.clip?.removeFromSuperview()
        if home != nil { view.frame = slot.frame }
        restore(view)
        view.applyTransform()
        if view.kind == "image" { view.applyImageLayer() }
        view.needsDisplay = true
    }

    /// Its clip and corners as its style says now (`FlightsIOS.restore`): an
    /// image flew clipped, and its interpolated radius, set on a backing
    /// layer, clipped too; a box pass in flight left the layer's radius to
    /// the flight, so the one it lifted with may be stale. The clip first:
    /// the box pass puts a radius on the layer only where it clips.
    private func restore(_ view: NodeView) {
        view.clipsToBounds = view.clipsItself
        view.layer?.masksToBounds = view.clipsToBounds
        view.applyBoxLayer()
    }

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
    func landFlights(inside view: NSView) {
        for f in flights.values where f.slot?.isDescendant(of: view) == true { landFlight(f) }
    }

    /// A reset ends every flight, its view and layer with it.
    func resetFlights() {
        for f in flights.values {
            f.view?.flightLook = nil
            f.view?.removeFromSuperview(); f.slot?.removeFromSuperview(); f.clip?.removeFromSuperview(); f.container?.removeFromSuperview()
        }
        flights = [:]
    }

    private func liftFlight(_ f: Flight) {
        // A document root is placed by `roots`, not by a parent: it lands in place.
        guard let view = views[f.id], let parent = view.superview, parent !== root, let content = view.window?.contentView, !f.source.rect.isNull,
              !DisplayPreferences.reducedMotion else {
            flights.removeValue(forKey: f.id)
            // Not flying (reduced motion, nothing captured): its place still
            // comes into view (D5).
            if let view = views[f.id], view.window != nil { afterBatch { [weak self, weak view] in if let view { self?.scrollIntoView(view) } } }
            return
        }
        let slot = FlightSlot(frame: view.frame)
        slot.wantsLayer = true
        slot.isHidden = true
        parent.addSubview(slot, positioned: .below, relativeTo: view)
        // Once the batch is done: a virtualized list hears a scroll made
        // inside one as no move of its own (LLP 1013.000 D5). The flight
        // re-reads its slot each frame, so it follows.
        afterBatch { [weak self, weak slot, weak f] in
            guard let self, let slot, let f else { return }
            self.scrollIntoView(slot)
            self.showFlight(f)
        }
        let layer = content.subviews.last as? FlightLayer ?? {
            let l = FlightLayer(frame: content.bounds)
            l.wantsLayer = true
            l.autoresizingMask = [.width, .height]
            content.addSubview(l)
            // Above every ranked sibling (LLP 1083.000 D4), as on iOS.
            l.setPaintForeground()
            return l
        }()
        f.view = view
        f.parent = parent
        f.slot = slot
        f.container = layer
        view.removeFromSuperview()
        if view.kind == "image" {
            layer.addSubview(view)
            view.layer?.masksToBounds = true
            view.flightLook = FlightLook(image: CGRect(origin: .zero, size: view.bounds.size))
        } else {
            // Its own look, at its own size, scaled in a clip (D4.4).
            let clip = FlightClip(frame: .zero)
            clip.wantsLayer = true
            clip.layer?.masksToBounds = true
            layer.addSubview(clip)
            clip.addSubview(view)
            f.clip = clip
            view.flightLook = FlightLook(image: CGRect(origin: .zero, size: view.bounds.size), scale: 1)
        }
        // Ranked among the flights by its rank, a clip as the view it holds
        // (`PaintOrder`).
        PaintOrder.changed(layer)
    }

    /// Resolve `slot`'s resting destination rectangle in `layer`: when an
    /// ancestor view is itself currently flying inside a moving/scaled
    /// `FlightClip`, remap through that ancestor's resting `slot` instead
    /// (LLP 1156.008.001 A2).
    private func restingRect(of slot: NSView, in layer: NSView) -> NSRect {
        var rect = slot.bounds
        var current: NSView = slot
        for _ in 0..<64 {
            var host: NSView? = current.superview
            var flyingAncestor: Flight?
            while let h = host, h !== layer {
                if let match = flights.values.first(where: { $0.view === h && $0.slot != nil }) {
                    flyingAncestor = match
                    break
                }
                host = h.superview
            }
            guard let match = flyingAncestor, let ancestorView = match.view, let ancestorSlot = match.slot else {
                return current.layer.flatMap { s in layer.layer.map { s.convert(rect, to: $0) } } ?? current.convert(rect, to: layer)
            }
            rect = current.convert(rect, to: ancestorView)
            current = ancestorSlot
        }
        return current.layer.flatMap { s in layer.layer.map { s.convert(rect, to: $0) } } ?? current.convert(rect, to: layer)
    }

    private func showFlight(_ f: Flight) {
        guard let view = f.view, let slot = f.slot, let layer = f.container, let content = layer.superview else { return }
        let p = f.progress
        // Through the layers, as the source was: ancestors' transforms count.
        let from = layer.layer.flatMap { l in content.layer.map { l.convert(f.source.rect, from: $0) } } ?? layer.convert(f.source.rect, from: content)
        let to = restingRect(of: slot, in: layer)
        func mix(_ a: CGFloat, _ b: CGFloat) -> CGFloat { a + (b - a) * p }
        let shown = NSRect(x: mix(from.minX, to.minX), y: mix(from.minY, to.minY),
                           width: max(0, mix(from.width, to.width)), height: max(0, mix(from.height, to.height)))
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if let clip = f.clip {
            // Scaled whole at its own layout, the slot's size, in a clip that
            // is the shown box (D4.4). AppKit's geometry knows nothing of a
            // layer's scale, so the view keeps its frame at its own size at
            // the clip's top left and its layer is scaled about that origin.
            let layout = slot.bounds.size
            let s = FlightScale.of(shown: shown.size, layout: layout) ?? 1
            let ratio = to.width / max(layout.width, 1)
            clip.frame = shown
            clip.layer?.cornerRadius = mix(f.source.radius, (view.cornerRadii(in: NSRect(origin: .zero, size: layout)).max() ?? 0) * ratio)
            view.frame = NSRect(origin: .zero, size: layout)
            view.flightLook = FlightLook(image: CGRect(origin: .zero, size: layout), scale: s)
            view.applyTransform() // the flight's scale, and a backdrop's box with it
            CATransaction.commit()
            return
        }
        view.frame = shown
        view.layer?.cornerRadius = mix(f.source.radius, view.cornerRadii(in: NSRect(origin: .zero, size: to.size)).max() ?? 0)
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

    /// Every scroller between the slot and the window scrolls by the least
    /// that shows it whole, innermost first, at once (LLP 1013.000 D5).
    private func scrollIntoView(_ slot: NSView) {
        var inner: NSView = slot
        while let sv = inner.enclosingScrollView, let doc = sv.documentView {
            doc.scrollToVisible(doc.convert(slot.bounds, from: slot))
            inner = sv
        }
    }

    private static func dropEmptyLayer(_ layer: NSView) {
        if layer.subviews.isEmpty { layer.removeFromSuperview() }
    }

    /// Where a flying image is drawn in its shown box, at `progress`: the
    /// image moves in points from A's drawn rectangle to B's, as on iOS
    /// (`FlightsIOS.swift`).
    static func flightImage(from: CGSize, fit start: CGRect, to: CGSize, fit end: CGRect, progress p: CGFloat) -> CGRect {
        func mix(_ a: CGFloat, _ b: CGFloat) -> CGFloat { a + (b - a) * p }
        return CGRect(x: mix(start.minX * from.width, end.minX * to.width), y: mix(start.minY * from.height, end.minY * to.height),
                      width: mix(start.width * from.width, end.width * to.width), height: mix(start.height * from.height, end.height * to.height))
    }
}
#endif
