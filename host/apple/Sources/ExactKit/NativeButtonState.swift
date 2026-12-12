#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Authored active properties, independent of the native control's state.
package struct NativeButtonState: Equatable {
    /// The pressed values, the keys a native control's capability is judged by.
    package var style: NodeStyle = [:]
    /// Who times each at each edge, the node's `press_timing` (PressTiming.swift).
    package var timing: BatchValue?

    package init() {}
    package init(_ owner: NodeView) {
        for key in ["press_background_color", "press_color", "press_opacity", "press_opacity_to", "press_scale", "press_translate", "press_translate_percent"] {
            style[key] = owner.style[key]
        }
        timing = owner.style["press_timing"]
    }

    /// Face rows retain the ownership of viewless text and symbols.
    package static func colorOwnership(_ base: ButtonFaceRows) -> (title: Bool, secondary: Bool, image: Bool) {
        func ownsColor(_ rows: NodeStyle) -> Bool { rows["written"]?.array?.contains(.string("text_color")) == true }
        return (ownsColor(base.title), ownsColor(base.subtitle), ownsColor(base.symbol) || base.symbol["tint_color"] != nil)
    }

    func properties(over base: ButtonFaceRows) -> ButtonFaceRows {
        let owns = Self.colorOwnership(base)
        var rows = ButtonFaceRows()
        rows.button["background_color"] = style["press_background_color"]
        if let ink = style["press_color"] {
            if !owns.title { rows.title["text_color"] = ink }
            if !owns.secondary { rows.subtitle["text_color"] = ink }
            if !owns.image { rows.symbol["tint_color"] = ink }
        }
        return rows
    }

    /// Presentation-only overrides keep the native control's tracking geometry.
    func present(on owner: NodeView, down: Bool, motion: inout ActiveMotion, at now: CFTimeInterval = CACurrentMediaTime()) {
        #if os(macOS)
        guard let layer = owner.layer else { return }
        #else
        let layer = owner.layer
        #endif
        ActivePresentation.apply(style, timing: timing, to: layer, down: down, motion: &motion, origin: owner.transformOriginPoint,
                                 opacityFactor: owner.filterOpacityFactor, baseOpacity: owner.ownOpacity * owner.filterOpacityFactor,
                                 at: now) { [weak owner] due in owner?.refreshNativeActivePresentation(at: due) }
    }
}

extension NodeView {
    /// Reject only at the host projection that knows which native API will draw.
    @discardableResult
    package func rejectNativeActiveProperties(on component: String, supporting supported: Set<String> = []) -> Bool {
        let unsupported = NativeButtonState(self).style.keys.filter { !supported.contains($0) }
        let names = Set(unsupported.map { key in
            switch key {
            case "press_color": return "color"
            case "press_background_color": return "background-color"
            case "press_scale": return "-exact-press-scale"
            case "press_translate", "press_translate_percent": return "translate"
            default: return "opacity"
            }
        }).sorted()
        let message = names.isEmpty ? nil : "node #\(id): :active \(names.joined(separator: ", ")) cannot be represented by \(component). Refusing the active overrides; remove those properties. Keeping \(component)."
        if message != nativeActiveRefusals[component] {
            nativeActiveRefusals[component] = message
            if let message { presenter?.session?.log(message) }
        }
        return names.isEmpty
    }

    /// Journal once when a native `select` drops authored `:hover`/`:focus-visible` looks.
    package func rejectNativeSelectLooks(on component: String) {
        let base = pressPaint.lookBase ?? style
        let states = [("hover", ":hover"), ("focus_visible", ":focus-visible")].compactMap { Self.look($0.0, in: base) != nil ? $0.1 : nil }
        let message = states.isEmpty ? nil : "node #\(id): \(states.joined(separator: ", ")) looks cannot be represented by \(component). Dropping authored look overrides; set appearance=\"none\" for a custom box. Keeping \(component)."
        if message != nativeActiveRefusals[component] { nativeActiveRefusals[component] = message; if let message { presenter?.session?.log(message) } }
    }

    package var nativeButtonColorOwnership: (title: Bool, secondary: Bool, image: Bool)? {
        guard isNativeButton, let face else { return nil }
        return NativeButtonState.colorOwnership(face.rows)
    }

    func refreshNativeActivePresentation(at now: CFTimeInterval = CACurrentMediaTime()) {
        #if os(macOS)
        guard let button = presenter?.controls.controls[id] as? NativeButtonMac else { return }
        button.written?.active.present(on: self, down: button.isEnabled && button.cell?.isHighlighted == true, motion: &button.activeMotion, at: now)
        #else
        guard let button = presenter?.controls.controls[id] as? NativeButtonIOS else { return }
        button.written?.active.present(on: self, down: button.isEnabled && button.isHighlighted, motion: &button.activeMotion, at: now)
        #endif
    }
}

/// A native control's authored active properties in motion (LLP 1061 D7
/// "Timing" item 6), each one's progress toward its pressed value: a written
/// `transition` times them as on a custom node, an edge with no list of its
/// own taking the platform's, and with neither list written they land at
/// once, adding no curve to the control's own feedback.
package struct ActiveMotion {
    /// The edge the properties last turned toward.
    var down = false
    /// When they last turned down, on the host's clock.
    var at: CFTimeInterval = 0
    /// A release that came before the press was ever on screen, held one
    /// frame with each property landed pressed (item 3).
    var releaseHeld = false
    var opacity = PressFeedback(from: 0, to: 0, start: 0)
    var translate = PressFeedback(from: 0, to: 0, start: 0)
    var scale = PressFeedback(from: 0, to: 0, start: 0)
    package init() {}

    /// An edge at `now`: each property toward `down` on that edge's timing
    /// in `timing` (a style's `press_timing`); `distances` are how far each
    /// moves (opacity, translate, scale).
    mutating func turn(_ down: Bool, timing: BatchValue?, distances: (Double, Double, Double), at now: CFTimeInterval) {
        self.down = down
        if down { at = now }
        let target: CGFloat = down ? 1 : 0
        func edge(_ property: PressProperty) -> PressEdgeTiming {
            // Under the agent's clock everything lands (item 4); with no list
            // the style carries no `press_timing`.
            ExactEnv.agentFreezes || timing == nil ? .atOnce : PressEdgeTiming.of(timing, property, down: down)
        }
        opacity.aim(target, at: now, timing: edge(.opacity), property: .opacity, rest: 0, pressed: 1, distance: distances.0)
        translate.aim(target, at: now, timing: edge(.translate), property: .translate, rest: 0, pressed: 1, distance: distances.1)
        scale.aim(target, at: now, timing: edge(.scale), property: .scale, rest: 0, pressed: 1, distance: distances.2)
    }

    /// Each property landed pressed at `now`.
    mutating func land(at now: CFTimeInterval) {
        let pressed = PressFeedback(from: 1, to: 1, start: now, curve: .still)
        (opacity, translate, scale) = (pressed, pressed, pressed)
    }
}

/// A native control's authored opacity, offset and scale, shown over the
/// control's own feedback and moved as `ActiveMotion` says.
package enum ActivePresentation {
    package static func restore(_ layer: CALayer) {
        PressTranslation.restore(layer)
        layer.removeAnimation(forKey: "nativeActiveOpacity")
        layer.removeAnimation(forKey: "nativeActiveScale")
    }
    /// The authored properties at `motion`'s progress at `now`, turned
    /// toward `down` first where that is an edge. Called again for any native
    /// update, it leaves a motion in flight as it is. A timed release that
    /// comes before the press was presented (item 3) lands the press and asks
    /// `again` to present it once more a frame later, at the time the release
    /// is due, which lets it go.
    package static func apply(_ style: NodeStyle, timing: BatchValue?, to layer: CALayer, down: Bool, motion: inout ActiveMotion,
                              origin: CGPoint? = nil, opacityFactor: Float = 1, baseOpacity: Float? = nil,
                              at now: CFTimeInterval = CACurrentMediaTime(), again: @escaping (CFTimeInterval) -> Void) {
        // A style batch can refresh active state before the filter writes its model opacity.
        let base = baseOpacity ?? layer.opacity
        let pressedOpacity = style["press_opacity_to"]?.number.map { Float(min(1, max(0, $0))) * opacityFactor }
            ?? base * Float(min(1, max(0, style["press_opacity"]?.number ?? 1)))
        let depth = pressedOpacity - base
        let scale = style["press_scale"]?.number.flatMap { $0.isFinite && $0 > 0 ? CGFloat($0) : nil } ?? 1
        func turn(_ down: Bool) {
            let offset = PressTranslation.offset(style, bounds: layer.bounds)
            motion.turn(down, timing: timing, distances: (Double(abs(depth)), Double(max(abs(offset[0]), abs(offset[1]))), Double(abs(scale - 1))), at: now)
        }
        if down {
            motion.releaseHeld = false
            if !motion.down { turn(true) }
        } else if motion.down {
            let due = motion.at + PressFeedback.unseen
            // With no list written the overrides follow the control's own
            // highlight, as UIKit and AppKit show it, adding nothing (item 6).
            if now >= due || timing == nil || ExactEnv.agentFreezes {
                motion.releaseHeld = false
                turn(false)
            } else if !motion.releaseHeld {
                motion.releaseHeld = true
                motion.land(at: now)
                DispatchQueue.main.asyncAfter(deadline: .now() + PressFeedback.unseen) { again(max(CACurrentMediaTime(), due)) }
            }
        }
        PressTranslation.apply(style, to: layer, ease: motion.translate, still: false, at: now)
        show(motion.opacity, on: layer, key: "nativeActiveOpacity", path: "opacity", additive: true, none: depth == 0, at: now) { depth * Float($0) }
        let origin = origin ?? CGPoint(x: layer.bounds.midX, y: layer.bounds.midY)
        let shift = CGPoint(x: origin.x - layer.bounds.minX - layer.bounds.width * layer.anchorPoint.x,
                            y: origin.y - layer.bounds.minY - layer.bounds.height * layer.anchorPoint.y)
        let model = layer.sublayerTransform
        show(motion.scale, on: layer, key: "nativeActiveScale", path: "sublayerTransform", additive: false, none: scale == 1, at: now) {
            let k = 1 + (scale - 1) * $0
            let about = CATransform3DTranslate(model, shift.x, shift.y, 0)
            return NSValue(caTransform3D: CATransform3DTranslate(CATransform3DScale(about, k, k, 1), -shift.x, -shift.y, 0))
        }
    }

    /// One property at `e`'s progress under `key`: none at rest (or where the
    /// property changes nothing), held once settled, else its curve, which a
    /// later call leaves running while it is the same.
    private static func show(_ e: PressFeedback, on layer: CALayer, key: String, path: String, additive: Bool, none: Bool,
                             at now: CFTimeInterval, _ value: (CGFloat) -> Any) {
        let settled = e.settled(at: now)
        if none || settled && e.to == 0 { layer.removeAnimation(forKey: key); return }
        if settled { hold(layer, key: key, path: path, value: value(e.to), additive: additive); return }
        let moving = e.animation(path, on: layer, value)
        if let running = layer.animation(forKey: key), running.beginTime == moving.beginTime, ends(running) == ends(moving) { return }
        moving.isAdditive = additive
        moving.fillMode = .both
        moving.isRemovedOnCompletion = e.to == 0
        layer.add(moving, forKey: key)
    }

    /// Where an animation ends.
    private static func ends(_ animation: CAAnimation) -> NSObject? {
        ((animation as? CABasicAnimation)?.toValue ?? (animation as? CAKeyframeAnimation)?.values?.last) as? NSObject
    }

    private static func hold(_ layer: CALayer, key: String, path: String, value: Any, additive: Bool) {
        if let target = value as? NSObject, let previous = layer.animation(forKey: key) as? CABasicAnimation,
           previous.toValue as? NSObject == target, previous.fromValue as? NSObject == target, previous.isAdditive == additive { return }
        let animation = CABasicAnimation(keyPath: path)
        animation.fromValue = value
        animation.toValue = value
        animation.isAdditive = additive
        animation.duration = .greatestFiniteMagnitude
        animation.isRemovedOnCompletion = false
        layer.add(animation, forKey: key)
    }
}
