#if os(iOS) || os(tvOS)
import UIKit

extension NodeView {
    /// Paints the box's fill on a sublayer inside `box`, masking to differing radii (`shaped`) or
    /// confining the fill away from an ancestor-cover strip so `layer.backgroundColor` paints nothing there.
    func applyBoxFill(_ color: CGColor?, in box: CGRect, cornerRadius: CGFloat, maskedCorners: CACornerMask,
                      cornerCurve: CALayerCornerCurve, shaped: Bool, animateGeometry: Bool = false) {
        guard let color else {
            boxFill?.removeFromSuperlayer()
            boxFill = nil
            return
        }
        let fill = (boxFill as? BoxPartLayer) ?? BoxPartLayer()
        let mounted = fill.superlayer === layer
        if !mounted {
            boxFill?.removeFromSuperlayer()
            boxFill = fill
            insertBoxSublayer(fill)
        }
        if fill.frame != box {
            if mounted && animateGeometry && !shaped {
                CATransaction.begin()
                CATransaction.setDisableActions(false)
                fill.frame = box
                CATransaction.commit()
            } else {
                fill.frame = box
            }
        }
        if fill.backgroundColor != color { fill.backgroundColor = color }
        if shaped {
            let mask = (fill.mask as? CAShapeLayer) ?? CAShapeLayer()
            let path = roundedPath(in: fill.bounds).cgPath
            if mask.path != path { mask.path = path }
            if fill.mask !== mask { fill.mask = mask }
            if fill.cornerRadius != 0 { fill.cornerRadius = 0 }
        } else {
            if fill.mask != nil { fill.mask = nil }
            if fill.cornerRadius != cornerRadius { fill.cornerRadius = cornerRadius }
            if cornerRadius > 0, fill.maskedCorners != maskedCorners { fill.maskedCorners = maskedCorners }
            if fill.cornerCurve != cornerCurve { fill.cornerCurve = cornerCurve }
        }
    }
}
#endif
