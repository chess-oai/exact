// What masks a node's layer on AppKit, as on UIKit (`IOS/BoxMaskIOS.swift`):
// CSS `clip-path`, an overflow clip with shaped corners (LLP 1077 D1), and
// CSS `mask-image` (LLP 1077 D2), composed, the shaped clip on the children's
// clip box when there is one. A filtered box's picture takes the same
// composition. A material's effect view takes the gradient as its
// `maskImage`, which AppKit composites with the effect: the blur fades and
// the node's children, unlike CSS's, do not.
#if os(macOS)
import AppKit

extension NodeView {
    /// The layer's mask, rebuilt where the box's size is known.
    func applyBoxMask() {
        // A layout transition's surface clips with a mask of its own
        // (`Surface.swift`) until it ends.
        guard surface == nil, let layer else { return }
        // A frame's holder carries the page's clip-path and corner mask in its
        // own bounds so the node's untransformed layer never clips it out (`FrameScaleMac.swift`).
        // When `BoxFilter` is active, outer shadows move into the holder and any
        // overflow clip moves onto `holder.clipView`; otherwise the outer shadow
        // stays on the node's layer with the authored mask in transformed coordinates.
        let holder = frameHolder?.layer
        let holderClip = frameHolder?.clipView?.layer
        let stand = backdropStand
        let target = holder ?? layer
        let clipLayer = clipBox?.layer ?? (materialClipsContent ? materialContent?.layer : nil)
        let boxClip = holderClip ?? clipLayer
        let caster = holder != nil && !hasBoxFilter ? shadowCaster : nil
        let outline = overflowShapedOutline()
        let standOutline = stand != nil ? backdropShapedOutline() : nil
        let effect = materialView as? NSVisualEffectView, image = style["mask_image"]
        let key = BoxMaskState.Key(image: image, clip: style["clip_path"], outline: outline, size: bounds.size, dark: drawsDark,
                                   scale: pixelScale ?? 2, tint: gradientTintKey(for: image),
                                   clipBox: clipLayer != nil, filter: hasBoxFilter, material: effect != nil, materialOutline: nil,
                                   holder: holder != nil, holderClip: holderClip != nil, stand: stand != nil,
                                   standOutline: standOutline, caster: caster != nil)
        let state = BoxMaskState.of(self)
        if state.key == key, boxClip?.mask === state.boxMask,
           (stand == nil ? state.standMask == nil : stand?.mask === state.standMask),
           (hasBoxFilter ? (holder == nil || layer.mask == nil) : target.mask === state.layerMask && (holder == nil || layer.mask == nil)),
           (caster == nil ? shadowCaster?.authoredMask == nil : caster?.authoredMask === state.casterMask),
           effect?.maskImage === state.effectMask as? NSImage { return }
        state.key = key
        (clipPath, clipRule) = (ClipPath.path(style["clip_path"], size: bounds.size), ClipPath.rule(style["clip_path"]))
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        let shaped = ClipPath.mask(outline)
        if let boxClip { boxClip.mask = holderClip != nil || holder == nil ? shaped : nil }
        state.boxMask = boxClip?.mask
        if let stand {
            stand.mask = composedMask(shaped: ClipPath.mask(standOutline))
            state.standMask = stand.mask
        } else {
            state.standMask = nil
        }
        guard !hasBoxFilter else {
            if holder != nil, layer.mask != nil { layer.mask = nil }
            shadowCaster?.setAuthoredMask(nil)
            state.casterMask = nil
            return noteClipLayer(nil)
        }
        defer { state.layerMask = target.mask; state.casterMask = caster?.authoredMask; state.effectMask = effect?.maskImage }
        if let effect {
            if let gradient = GradientLink.gradient(style["mask_image"], tint: gradientTint) {
                let size = effect.bounds.size, dark = drawsDark
                effect.maskImage = NSImage(size: size, flipped: true) { rect in
                    if let ctx = NSGraphicsContext.current?.cgContext {
                        gradient.paint(ctx, clip: CGPath(rect: rect, transform: nil), box: rect, dark: dark)
                    }
                    return true
                }
            } else if effect.maskImage != nil {
                effect.maskImage = nil
            }
            if holder != nil, layer.mask != nil { layer.mask = nil }
            let ownShaped = boxClip == nil ? shaped : nil
            target.mask = clipMask(shaped: ownShaped)
            shadowCaster?.setAuthoredMask(caster != nil ? clipMask(shaped: nil) : nil)
            return noteClipLayer(ownShaped != nil ? nil : target.mask)
        }
        if holder != nil, layer.mask != nil { layer.mask = nil }
        let ownShaped = boxClip == nil ? shaped : nil
        target.mask = composedMask(shaped: ownShaped)
        shadowCaster?.setAuthoredMask(caster != nil ? composedMask(shaped: nil) : nil)
        noteClipLayer(style["mask_image"] != nil || ownShaped != nil ? nil : target.mask)
    }

    /// `mask-image` over `clip-path` over the shaped corners, as one mask.
    func composedMask(shaped: CALayer?) -> CALayer? {
        let clip = clipMask(shaped: shaped)
        guard let layer, let gradient = GradientLink.gradient(style["mask_image"], tint: gradientTint) else { return clip }
        if gradient.needsDrawing {
            // Conic and repeating masks use the drawn pixels (LLP 1077 D5, LLP 1066).
            let m = GradientImageMaskLayer()
            m.frame = layer.bounds
            m.contents = gradient.image(size: layer.bounds.size, scale: pixelScale ?? 2, dark: drawsDark)
            m.mask = clip
            return m
        }
        let g = CAGradientLayer()
        g.frame = layer.bounds
        gradient.apply(g, bounds: g.bounds, box: g.bounds, dark: drawsDark)
        g.mask = clip
        return g
    }

    /// The shaped corners masked by `clip-path` when both are there.
    private func clipMask(shaped: CALayer?) -> CALayer? {
        let authored = ClipPath.mask(clipPath, clipRule)
        guard let shaped else { return authored }
        shaped.mask = authored
        return shaped
    }

    /// The border box's outline when the node clips its overflow and the
    /// layer's radius cannot say it: shaped corners, or four equal elliptical
    /// ones (`ClipPath.swift`).
    func shapedClip() -> CALayer? { ClipPath.mask(shapedOutline()) }
    func shapedOutline() -> CGPath? { overflowShapedOutline() }

    /// Shaped or elliptical corner outline for overflow clipping (and direct
    /// non-holder `backdrop-filter` clipping).
    func overflowShapedOutline() -> CGPath? {
        // A one-axis clip is square (CSS Overflow 3 §3.1).
        if clipsOneAxis { return nil }
        let holder = frameHolder
        let ownClipLayer = clipBox?.layer ?? (materialClipsContent ? materialContent?.layer : nil)
        let clips = holder != nil ? overflowClips : (clipsToBounds || ownClipLayer != nil)
        let clipLayer = holder?.clipView?.layer ?? holder?.layer ?? ownClipLayer ?? layer
        if clips, let shape = CornerShape(style["corner_shape"]),
           !(shape.isAppleContinuous && (clipLayer?.cornerRadius ?? 0) > 0) {
            return roundedPath(in: bounds).cgPath
        }
        return ellipticalClipPath(clips: clips)
    }

    /// Shaped or elliptical corner outline for `backdropStand`, which always
    /// clips its `backgroundFilters` to the iframe's border box.
    func backdropShapedOutline() -> CGPath? {
        guard let stand = backdropStand else { return nil }
        if let shape = CornerShape(style["corner_shape"]),
           !(shape.isAppleContinuous && stand.cornerRadius > 0) {
            return roundedPath(in: bounds).cgPath
        }
        return ellipticalClipPath(clips: true)
    }
}
#endif
