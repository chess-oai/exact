// @ref LLP 1035.002 D4 — Contract motion that Core Animation plays held at
// `speed` 0 (LLP 1055.001), read where it is shown. The animation leaves the
// layer's model at rest, and `render(in:)` and a view's conversions read the
// model alone, so for the length of a read (`sample`, `layout`) the held value
// is written onto the model and then put back. A development build's alone:
// `Package.swift` leaves this file out of a production one (LLP 1047.001,
// "The agent in production").
import QuartzCore
#if os(iOS) || os(tvOS)
import UIKit
#else
import AppKit
#endif

extension CAAnimation {
    /// Contract motion held at `speed` 0, at the agent's clock or by an authored pause (`CssAnimations.make`), so a
    /// read tells it from a platform view's own paused animation (`CALayer.showHeldMotion`). A `CAAnimation` keeps a
    /// value for any key, and a layer keeps it on the copy it adds (Core Animation Programming Guide, "Key-Value
    /// Coding Extensions").
    package var holdsContractMotion: Bool {
        get { value(forKey: "exactContractMotion") as? Bool == true }
        set { setValue(newValue, forKey: "exactContractMotion") }
    }
}

extension CALayer {
    /// The layers whose models a read holds as their held motion shows (`showHeldMotion`).
    private nonisolated(unsafe) static var heldMotionShown: Set<ObjectIdentifier> = []

    /// Whether a read holds this layer's model as its held motion shows. Writing a layer's transform can make AppKit
    /// ask its view to display again, and `render(in:)` runs that display. The read flushed what was pending first, so
    /// that display has nothing of the view's own to apply, and would put its model back over what is shown: it leaves
    /// such a layer alone (`NodeView.updateLayer` and `applyTransform` on macOS).
    package var showsHeldMotion: Bool { CALayer.heldMotionShown.contains(ObjectIdentifier(self)) }

    /// Writes onto the model of this layer, and of every layer under it, masks included, the value its presentation
    /// shows for each property that only Contract motion held at `speed` 0 drives (`CAAnimation.holdsContractMotion`),
    /// and answers what puts each model back. It goes no deeper than a layer in `others`, which a read shows on its
    /// own. Between the two, a read of the live tree sees that motion where Core Animation shows it, as it sees motion
    /// the engine samples onto the model. A platform view's own paused animation is not Contract's, so its layer is
    /// never written.
    ///
    /// A property that anything else also animates (motion on the wall clock, a press's dim) keeps its model: its
    /// presentation mixes the two, and only Core Animation's own interpolation and composition could take the held part
    /// out. A presentation shows only what was committed, so the caller flushes first, calls this inside a transaction
    /// with actions disabled, and puts the models back before that transaction commits, with nothing writing them in
    /// between. Each property is written whole, as the presentation shows it: a transform's components, read one at a
    /// time from its matrix, lose the axis of a reflection.
    package func showHeldMotion(apartFrom others: Set<ObjectIdentifier> = []) -> () -> Void {
        var puts: [() -> Void] = [], pending: [CALayer] = [self]
        while let layer = pending.popLast() {
            pending.append(contentsOf: (layer.sublayers ?? []).filter { !others.contains(ObjectIdentifier($0)) })
            if let mask = layer.mask { pending.append(mask) }
            var held: [String] = [], shared: Set<String> = []
            for key in layer.animationKeys() ?? [] {
                guard let animation = layer.animation(forKey: key) else { continue }
                let properties = CALayer.properties(animation)
                guard animation.holdsContractMotion else { shared.formUnion(properties); continue }
                assert(animation.speed == 0, "Contract motion is marked held only at speed 0")
                // A write would lay a view out, scroll a scroll view, or rank or regroup layers.
                assert(!properties.contains { ["bounds", "zPosition", "mask", "sublayers"].contains($0) }, "Contract motion drives \(properties)")
                for property in properties where !held.contains(property) { held.append(property) }
            }
            let properties = held.filter { !shared.contains($0) }
            guard !properties.isEmpty, let presentation = layer.presentation() else { continue }
            let shows = ObjectIdentifier(layer)
            assert(!CALayer.heldMotionShown.contains(shows), "one read at a time shows a layer's held motion")
            CALayer.heldMotionShown.insert(shows)
            // Put back last, once the layer's models are.
            puts.append { CALayer.heldMotionShown.remove(shows) }
            #if os(iOS) || os(tvOS)
            let node = layer as? NodeLayer
            #endif
            func write(_ value: Any?, _ property: String) {
                #if os(iOS) || os(tvOS)
                // Passing, so its canvas captures nothing again (`transparencyChanged`).
                if let node { node.passing { node.setValue(value, forKey: property) }; return }
                #endif
                layer.setValue(value, forKey: property)
            }
            for property in properties {
                #if os(iOS) || os(tvOS)
                // A placed canvas child's surface draws it, at the opacity its writers asked for, which it keeps aside
                // from its layer's (`NodeLayer.drawnElsewhere`): a write would replace that.
                if property == "opacity", node?.drawnElsewhere == true { continue }
                #endif
                let model = layer.value(forKey: property)
                write(presentation.value(forKey: property), property)
                let shown = layer.value(forKey: property) as AnyObject?
                puts.append {
                    let now = layer.value(forKey: property) as AnyObject?
                    assert(now.map { $0.isEqual(shown) } ?? (shown == nil), "\(property) was written while held motion was shown")
                    write(model, property)
                }
            }
        }
        return { for put in puts.reversed() { put() } }
    }

    /// The model properties `animation` drives: each key path's first component (`transform` for
    /// `transform.scale.x`), a group's members' included.
    private static func properties(_ animation: CAAnimation) -> [String] {
        if let group = animation as? CAAnimationGroup { return (group.animations ?? []).flatMap(properties) }
        guard let keyPath = (animation as? CAPropertyAnimation)?.keyPath else { return [] }
        return [String(keyPath.prefix { $0 != "." })]
    }
}

extension Agent {
    /// `read`, with held Contract motion shown on each box in a window that holds Contract animations
    /// (`BoxAnimating.animatesBox`): on its layers, apart from other views' (`CALayer.showHeldMotion`). `layout`'s
    /// boxes are then where that motion is seen, a box's motion moving its descendants' boxes too, as
    /// `getBoundingClientRect` reads a running animation (LLP 1012 `layout`) and as `sample` reads its pixels. No layer
    /// of a box that holds none is visited.
    func showingHeldMotion<T>(_ read: () -> T) -> T {
        let views = presenter.views.values.filter { $0.window != nil }
        let own = Set(views.compactMap { view -> ObjectIdentifier? in (view.layer as CALayer?).map(ObjectIdentifier.init) })
        let moving = views.filter { presenter.boxAnimations.animatesBox($0.id) }.compactMap { $0.layer as CALayer? }
        CATransaction.flush()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        let puts = moving.map { $0.showHeldMotion(apartFrom: own) }
        defer { for put in puts.reversed() { put() }; CATransaction.commit() }
        return read()
    }
}
