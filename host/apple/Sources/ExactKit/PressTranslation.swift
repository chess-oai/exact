// LLP 1061 D7: the press's translate is added outside the node's own
// transform. Additive position animations keep layout and tracking geometry
// unchanged, and survive an authored transform or frame update while held.
import QuartzCore

package enum PressTranslation {
    package static func offset(_ style: NodeStyle, bounds: CGRect) -> [CGFloat] {
        let px = style["press_translate"]?.numbers ?? [0, 0]
        let pct = style["press_translate_percent"]?.numbers ?? [0, 0]
        guard px.count == 2, pct.count == 2 else { return [0, 0] }
        return [px[0] + pct[0] / 100 * bounds.width, px[1] + pct[1] / 100 * bounds.height]
    }

    package static func restore(_ layer: CALayer) {
        layer.removeAnimation(forKey: "pressTranslation")
    }

    private static func point(_ x: CGFloat, _ y: CGFloat) -> NSValue {
        #if os(macOS)
        NSValue(point: CGPoint(x: x, y: y))
        #else
        NSValue(cgPoint: CGPoint(x: x, y: y))
        #endif
    }

    /// The offset at `ease`'s progress at `now`: moving on its curve, else held.
    static func apply(_ style: NodeStyle, to layer: CALayer, ease: PressFeedback, still: Bool,
                      at now: CFTimeInterval = CACurrentMediaTime()) {
        let values = offset(style, bounds: layer.bounds)
        let settled = still || ease.settled(at: now)
        if values == [0, 0] || settled && ease.to == 0 { restore(layer); return }
        let animation: CAPropertyAnimation
        if settled {
            let held = CABasicAnimation(keyPath: "position")
            held.fromValue = point(values[0] * ease.to, values[1] * ease.to)
            held.toValue = held.fromValue
            held.duration = .greatestFiniteMagnitude
            animation = held
        } else {
            animation = ease.animation("position", on: layer) { point(values[0] * $0, values[1] * $0) }
        }
        animation.isAdditive = true
        animation.fillMode = .both
        animation.isRemovedOnCompletion = !settled && ease.to == 0
        layer.add(animation, forKey: "pressTranslation")
    }
}

extension NodeView {
    func refreshPressTranslation(_ style: NodeStyle? = nil) {
        if isNativeButton { refreshNativeActivePresentation(); return }
        guard pressPaint.shift.from != 0 || pressPaint.shift.to != 0 || pressPaint.shift.moves else { return }
        let paintLayer: CALayer? = layer
        guard let paintLayer else { return }
        PressTranslation.apply(style ?? self.style, to: paintLayer, ease: pressPaint.shift, still: ExactEnv.agentFreezes)
    }
}
