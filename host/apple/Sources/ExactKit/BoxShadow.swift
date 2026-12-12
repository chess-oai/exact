// CSS `box-shadow` on both Apple platforms (LLP 1064 D2, LLP 1077 D4): a
// list of outer and inset shadows with spread, the first on top. An outer
// shadow is a layer with no contents casting the border box's outline,
// grown by the spread, through `shadowPath` (no offscreen pass to find a
// shape); they share one container masked to what lies outside the border
// box, since CSS clips an outer shadow there, so it never shows through a
// translucent background, and a lone one is the container's own. Where iOS
// can paint an opaque box's fill again over the shadows (`cover`), the
// container takes no mask. The container is the node's lowest sublayer,
// under its children, as CSS paints it. An inset shadow casts a frame
// whose hole is the padding box shrunk by the spread, inward; they share a
// container masked to the padding box, over the background and under the
// border and children. A node that clips its overflow clips its children
// in a box of their own instead (`clipBox`), since clipping the node's
// layer would clip the shadow too. Core Animation's `shadowRadius` is a
// Gaussian's standard deviation; CSS's blur radius is twice that.
import CoreGraphics
import QuartzCore
#if os(iOS) || os(tvOS)
import UIKit
#else
import AppKit
#endif

/// One shadow of a `box-shadow` list, resolved for an appearance.
package struct BoxShadowSpec: Equatable {
    package var color: CGColor
    package var offset: CGSize
    package var blur: CGFloat
    package var spread: CGFloat
    package var inset: Bool

    /// The row's list (`style.rs`), the colours for `dark`; omitted `c` uses
    /// `currentColor`; transparent shadows are left out.
    static func list(_ value: BatchValue?, dark: Bool, contrast: Bool? = nil, elevated: Bool = false, tint: PlatformColor? = nil, currentColor: CGColor? = nil) -> [BoxShadowSpec] {
        (value?.array ?? []).compactMap { item in
            guard case .object(let o) = item, let off = o["o"]?.numbers, off.count == 2 else { return nil }
            let resolved = o["c"] != nil
                ? o["c"]?.cgColor(dark: dark, contrast: contrast, elevated: elevated, tint: tint)
                : currentColor
            guard let color = resolved, color.alpha > 0 else { return nil }
            return BoxShadowSpec(color: color,
                                 offset: CGSize(width: off[0], height: off[1]), blur: max(0, CGFloat(o["b"]?.number ?? 0)),
                                 spread: CGFloat(o["s"]?.number ?? 0), inset: o["i"] != nil)
        }
    }

    /// How far past the shape it reaches: three deviations, the offset and
    /// the spread.
    package var reach: CGFloat { 1.5 * blur + max(abs(offset.width), abs(offset.height)) + abs(spread) + 1 }
}

/// The outer shadows: a container masked to outside the border box, or with
/// the box's opaque fill over them (`cover`), one casting sublayer per shadow.
package final class ShadowCaster: CALayer {
    private let outside = CAShapeLayer()
    private var fill: CAShapeLayer?
    private var boxOrigin = CGPoint.zero
    package private(set) var authoredMask: CALayer?

    package override init() {
        super.init()
        outside.fillRule = .evenOdd
        mask = outside
    }
    override init(layer: Any) { super.init(layer: layer) }
    required init?(coder: NSCoder) { nil }

    /// One outer shadow (the GPU capture and the tests read the first).
    func cast(box: CGRect, outline: CGPath, color: CGColor, offset: CGSize, blur: CGFloat) {
        cast(box: box, outline: outline, shadows: [(outline, BoxShadowSpec(color: color, offset: offset, blur: blur, spread: 0, inset: false))])
    }

    /// `box` and the paths in the host layer's coordinates: `outline` the
    /// border box's, each shadow's shape its outline grown by its spread, and
    /// `extended` the box's extension (LLP 1123 D13), outside which the shadows
    /// paint as they do outside its outline.
    package func cast(box: CGRect, outline: CGPath, shadows: [(shape: CGPath, spec: BoxShadowSpec)], extended: CGRect? = nil, cover: CGColor? = nil) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        let reach = shadows.map(\.spec.reach).max() ?? 1
        let extent = box.insetBy(dx: -reach, dy: -reach)
        boxOrigin = CGPoint(x: -extent.minX, y: -extent.minY)
        // By bounds and position, which a transform (`place(through:)`) leaves defined.
        let size = CGRect(origin: .zero, size: extent.size)
        let centre = CGPoint(x: extent.minX + extent.width * anchorPoint.x, y: extent.minY + extent.height * anchorPoint.y)
        if bounds != size { bounds = size }
        if position != centre { position = centre }
        var local = CGAffineTransform(translationX: -extent.minX, y: -extent.minY)
        var localOutline: CGPath?
        func translated(_ shape: CGPath) -> CGPath? {
            if shape === outline {
                if let cached = localOutline { return cached }
                let copy = shape.copy(using: &local)
                localOutline = copy
                return copy
            }
            return shape.copy(using: &local)
        }
        func cast(_ layer: CALayer, _ shape: CGPath, _ spec: BoxShadowSpec) {
            layer.shadowPath = translated(shape)
            if layer.shadowColor != spec.color { layer.shadowColor = spec.color }
            if layer.shadowOffset != spec.offset { layer.shadowOffset = spec.offset }
            if layer.shadowRadius != spec.blur / 2 { layer.shadowRadius = spec.blur / 2 }
            if layer.shadowOpacity != 1 { layer.shadowOpacity = 1 }
        }
        // One shadow (most boxes) this layer casts itself, its mask clipping
        // its own shadow as it would a sublayer's: a layer fewer a box.
        var casts = (sublayers ?? []).filter { $0 !== fill }
        if shadows.count == 1 {
            for layer in casts { layer.removeFromSuperlayer() }
            cast(self, shadows[0].shape, shadows[0].spec)
        } else {
            if shadowOpacity != 0 { shadowOpacity = 0; shadowPath = nil }
            // The first shadow on top: the last cast.
            while casts.count > shadows.count { casts.removeLast().removeFromSuperlayer() }
            while casts.count < shadows.count {
                let l = CALayer()
                if let fill, fill.superlayer === self { insertSublayer(l, below: fill) } else { addSublayer(l) }
                casts.append(l)
            }
            for (layer, (shape, spec)) in zip(casts, shadows.reversed()) {
                if layer.frame != bounds { layer.frame = bounds }
                cast(layer, shape, spec)
            }
        }
        // The box's opaque fill painted again over the shadows, unmasked, in
        // place of the mask, an offscreen pass every frame: the shadow is
        // the host layer's sublayer, over its own fill.
        if let cover, extended == nil {
            if mask !== authoredMask { mask = authoredMask }
            positionAuthoredMask()
            let f = fill ?? CAShapeLayer()
            fill = f
            if f.superlayer !== self { addSublayer(f) }
            if f.frame != bounds { f.frame = bounds }
            f.path = translated(outline)
            if f.fillColor != cover { f.fillColor = cover }
            return
        }
        fill?.removeFromSuperlayer(); fill = nil
        if mask !== outside { mask = outside }
        if outside.mask !== authoredMask { outside.mask = authoredMask }
        let hole = CGMutablePath()
        hole.addRect(CGRect(origin: .zero, size: extent.size))
        if let extended {
            // The strips past the border box, even-odd: the border box's corners outside the outline still show it
            hole.addRect(extended.applying(local))
            hole.addRect(box.applying(local))
        }
        if let path = translated(outline) { hole.addPath(path) }
        outside.frame = CGRect(origin: .zero, size: extent.size)
        outside.path = hole
        positionAuthoredMask()
    }

    /// Applies an authored `clip-path` or `mask-image` in the shadowed box's
    /// coordinates when the host layer stays unmasked (for example a
    /// `FrameScaleHolder` iframe whose outer shadow casts on the node's layer).
    package func setAuthoredMask(_ mask: CALayer?) {
        guard authoredMask !== mask else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        authoredMask = mask
        if fill != nil {
            self.mask = mask
        } else {
            outside.mask = mask
        }
        positionAuthoredMask()
    }

    private func positionAuthoredMask() {
        guard let authoredMask else { return }
        let size = authoredMask.bounds.size
        let origin = CGPoint(x: boxOrigin.x + size.width * authoredMask.anchorPoint.x,
                             y: boxOrigin.y + size.height * authoredMask.anchorPoint.y)
        if authoredMask.position != origin { authoredMask.position = origin }
    }

    /// Drawn through `g`, an affine map of the host layer's coordinates, as
    /// the box it shadows is drawn (`FrameScaleMac.swift`).
    func place(through g: CGAffineTransform) {
        let c = position
        let t = CGAffineTransform(translationX: c.x, y: c.y).concatenating(g).concatenating(CGAffineTransform(translationX: -c.x, y: -c.y))
        guard !CATransform3DIsAffine(transform) || affineTransform() != t else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        setAffineTransform(t)
        CATransaction.commit()
    }

    /// The first shadow's colour, as a single caster's was (tests, captures).
    var firstColor: CGColor? { shadowOpacity > 0 ? shadowColor : sublayers?.last { $0 !== fill }?.shadowColor }

    /// Draws the outer shadows into a top-left flipped bitmap context (`BoxFilter`),
    /// since `CALayer.render(in:)` omits Core Animation layer shadows.
    package func drawShadows(in ctx: CGContext, scale: CGFloat) {
        guard !isHidden, opacity > 0 else { return }
        ctx.saveGState()
        defer { ctx.restoreGState() }
        ctx.translateBy(x: position.x, y: position.y)
        ctx.concatenate(affineTransform())
        ctx.translateBy(x: -bounds.width * anchorPoint.x, y: -bounds.height * anchorPoint.y)
        if opacity < 1 { ctx.setAlpha(CGFloat(opacity)) }
        if mask === outside, let hole = outside.path {
            ctx.addPath(hole)
            ctx.clip(using: .evenOdd)
        }
        func drawLayer(_ layer: CALayer) {
            guard !layer.isHidden, layer.shadowOpacity > 0,
                  let path = layer.shadowPath, let color = layer.shadowColor else { return }
            ctx.saveGState()
            if layer.shadowOpacity < 1 { ctx.setAlpha(CGFloat(layer.shadowOpacity)) }
            ctx.castShadow(path, offset: layer.shadowOffset, blur: layer.shadowRadius * 2, color: color, rule: .winding, scale: scale)
            ctx.restoreGState()
        }
        if shadowOpacity > 0 {
            drawLayer(self)
        } else {
            for sub in sublayers ?? [] where sub !== fill { drawLayer(sub) }
        }
    }
}

/// The inset shadows: a container masked to the padding box, one sublayer
/// per shadow casting a frame inward (LLP 1077 D4).
package final class InsetShadowCaster: CALayer {
    private let inside = CAShapeLayer()

    package override init() {
        super.init()
        mask = inside
    }
    override init(layer: Any) { super.init(layer: layer) }
    required init?(coder: NSCoder) { nil }

    /// `padding` the padding box's outline; each shadow's hole the padding
    /// box shrunk by its spread, all in the host layer's coordinates.
    package func cast(box: CGRect, padding: CGPath, shadows: [(hole: CGPath, spec: BoxShadowSpec)]) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        if frame != box { frame = box }
        var local = CGAffineTransform(translationX: -box.minX, y: -box.minY)
        inside.frame = bounds
        inside.path = padding.copy(using: &local)
        var casts = sublayers ?? []
        while casts.count > shadows.count { casts.removeLast().removeFromSuperlayer() }
        while casts.count < shadows.count { let l = CALayer(); addSublayer(l); casts.append(l) }
        for (layer, (hole, spec)) in zip(casts, shadows.reversed()) {
            if layer.frame != bounds { layer.frame = bounds }
            // A frame around the hole, far enough out that its blur never
            // shows an outer edge; Core Animation fills a shadow path by the
            // non-zero rule, so the hole runs the other way round.
            let frame = CGMutablePath()
            frame.addRect(bounds.insetBy(dx: -spec.reach - bounds.width, dy: -spec.reach - bounds.height))
            if let h = hole.copy(using: &local) { frame.addPath(BoxShadowSpec.reversed(h)) }
            layer.shadowPath = frame
            if layer.shadowColor != spec.color { layer.shadowColor = spec.color }
            if layer.shadowOffset != spec.offset { layer.shadowOffset = spec.offset }
            if layer.shadowRadius != spec.blur / 2 { layer.shadowRadius = spec.blur / 2 }
            if layer.shadowOpacity != 1 { layer.shadowOpacity = 1 }
        }
    }
}

extension BoxShadowSpec {
    /// A closed path of lines and cubics, traced the other way round.
    static func reversed(_ path: CGPath) -> CGPath {
        // Each segment as its start, controls and end.
        var segments: [[CGPoint]] = [], start = CGPoint.zero, current = CGPoint.zero
        path.applyWithBlock { e in
            let p = e.pointee.points
            switch e.pointee.type {
            case .moveToPoint: start = p[0]; current = p[0]
            case .addLineToPoint: segments.append([current, p[0]]); current = p[0]
            case .addQuadCurveToPoint: segments.append([current, p[0], p[1]]); current = p[1]
            case .addCurveToPoint: segments.append([current, p[0], p[1], p[2]]); current = p[2]
            case .closeSubpath: if current != start { segments.append([current, start]) }; current = start
            @unknown default: break
            }
        }
        let out = CGMutablePath()
        guard let last = segments.last?.last else { return out }
        out.move(to: last)
        for s in segments.reversed() {
            switch s.count {
            case 2: out.addLine(to: s[0])
            case 3: out.addQuadCurve(to: s[0], control: s[1])
            default: out.addCurve(to: s[0], control1: s[2], control2: s[1])
            }
        }
        out.closeSubpath()
        return out
    }

    /// A corner radius grown by a spread (CSS Backgrounds 3 §7.1.1): a square
    /// corner stays square, and a radius smaller than the spread grows less.
    static func spreadRadius(_ r: CGFloat, _ spread: CGFloat) -> CGFloat {
        if r <= 0 { return 0 }
        if spread < 0 { return max(0, r + spread) }
        let ratio = r / spread
        return r + spread * (ratio >= 1 ? 1 : 1 + pow(ratio - 1, 3))
    }
}

extension NodeView {
    /// The section owns hover and focus; its card owns their shadow paint.
    var groupedShadowCard: NodeView? {
        guard props["semanticTag"] == "section", nodeSuperview?.props["listStyle"] != nil else { return nil }
        return childNodes.first {
            !["header", "footer"].contains($0.props["semanticTag"] ?? "")
        }
    }

    #if os(iOS) || os(tvOS)
    /// Includes shadows a later hover, focus, or appearance change could bring.
    package var mayCastGroupedCardShadow: Bool {
        func hasLookShadow(_ style: NodeStyle) -> Bool {
            Self.look("hover", in: style)?["box_shadow"]?.array?.isEmpty == false
                || Self.look("focus_visible", in: style)?["box_shadow"]?.array?.isEmpty == false
        }
        let base = pressPaint.lookBase ?? style
        if props["defaultSurfaceShadow"] != nil || base["box_shadow"]?.array?.isEmpty == false || hasLookShadow(base) {
            return true
        }
        guard let section = nodeSuperview, section.groupedShadowCard === self else { return false }
        return hasLookShadow(section.style)
    }
    #endif

    /// The `box-shadow` list resolved for the view's appearance; a popover's
    /// default surface's shadow where its author wrote none (`defaultSurface`).
    package var boxShadows: [BoxShadowSpec] {
        if groupedShadowCard != nil { return [] }
        var value = style["box_shadow"]
        var colorOwner: NodeView = self
        if let section = nodeSuperview, section.groupedShadowCard === self {
            for (state, on) in [("hover", section.pressPaint.hovered || section.holds("hover")),
                                ("focus_visible", section.pressPaint.focusShown || section.holds("focus-visible"))] where on && !section.disabled {
                if let shadow = Self.look(state, in: section.style)?["box_shadow"] {
                    value = shadow
                    colorOwner = section
                }
            }
        }
        guard let value else { return defaultSurfaceShadow.map { [$0] } ?? [] }
        let current = colorOwner.color("text_color", SystemColor.canvasText).cgColor
        let list = BoxShadowSpec.list(value, dark: drawsDark, contrast: drawsHighContrast, elevated: drawsElevated, tint: ownTint(for: value), currentColor: current)
        return list.isEmpty ? defaultSurfaceShadow.map { [$0] } ?? [] : list
    }

    /// A projected card uses the node's corners at its native size.
    package func boxShadowShape(in box: CGRect, spread: CGFloat = 0, inset: Bool = false) -> CGPath {
        let sizes = BorderPaint.reduced(BorderPaint.radii(style, in: box), in: box)
        let grown = box.insetBy(dx: inset ? spread : -spread, dy: inset ? spread : -spread)
        guard grown.width > 0, grown.height > 0 else { return CGMutablePath() }
        let radius = { (r: CGFloat) in inset ? max(0, r - spread) : BoxShadowSpec.spreadRadius(r, spread) }
        let radii = sizes.map { CGSize(width: radius($0.width), height: radius($0.height)) }
        return BorderPaint.roundedRect(grown, radii, shape: CornerShape(style["corner_shape"]))
    }

    /// The first outer shadow's colour; nil when there is none.
    var shadowColor: CGColor? { boxShadows.first { !$0.inset }?.color }

    /// The first outer shadow's offset and CSS blur radius.
    var shadowGeometry: (x: CGFloat, y: CGFloat, blur: CGFloat) {
        guard let s = boxShadows.first(where: { !$0.inset }) else { return (0, 0, 0) }
        return (s.offset.width, s.offset.height, s.blur)
    }

    #if os(iOS) || os(tvOS)
    /// Clears a single outer `box-shadow` cast directly on `layer`, without touching `BoxFilter`'s drop-shadow.
    package func clearOwnBoxShadow() {
        guard hasOwnBoxShadow else { return }
        hasOwnBoxShadow = false
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if layer.shadowOpacity != 0 { layer.shadowOpacity = 0 }
        if layer.shadowPath != nil { layer.shadowPath = nil }
        if layer.shadowColor != nil { layer.shadowColor = nil }
        if layer.shadowRadius != 0 { layer.shadowRadius = 0 }
        if layer.shadowOffset != .zero { layer.shadowOffset = .zero }
        CATransaction.commit()
    }
    #endif

    /// The casters onto the layer: the outer ones at its bottom, cast from
    /// the border box; the inset ones over the box's paint; or gone.
    /// `cover` is the box's opaque fill over its whole border box, which the
    /// outer shadows then paint over themselves instead of a mask; `direct`
    /// allows a single outer shadow on iOS/tvOS to cast straight from `layer`
    /// via `shadowPath` when `layer` itself paints that opaque fill unclipped.
    func applyShadow(outline makeOutline: @autoclosure () -> CGPath, radii precomputedRadii: [CGSize]? = nil, cover: CGColor? = nil, direct: Bool = false) {
        #if os(macOS)
        let hadShadow = shadowCaster != nil || insetCaster != nil
        defer { if materialView != nil, hadShadow != (shadowCaster != nil || insetCaster != nil) { applyTransform() } }
        #endif
        defer { overflowClipGeometryChanged() }
        if let card = groupedShadowCard {
            card.syncShadowClip()
            #if os(macOS)
            card.applyClipRadius()
            card.applyShadow()
            #else
            card.applyBoxLayer()
            #endif
        }
        if cssVisibilityHidden {
            #if os(iOS) || os(tvOS)
            clearOwnBoxShadow()
            #endif
            shadowCaster?.removeFromSuperlayer(); shadowCaster = nil
            insetCaster?.removeFromSuperlayer(); insetCaster = nil
            #if os(macOS)
            removeShadowStand()
            #endif
            return
        }
        #if os(iOS) || os(tvOS)
        let host: CALayer? = layer
        #else
        let host = layer
        #endif
        let all = surface == nil && bounds.width > 0 && bounds.height > 0 ? boxShadows : []
        // No shadow, the usual case, needs no outline: a batch that frames thousands of boxes builds none.
        guard !all.isEmpty else {
            #if os(iOS) || os(tvOS)
            clearOwnBoxShadow()
            #endif
            shadowCaster?.removeFromSuperlayer(); shadowCaster = nil
            #if os(macOS)
            removeShadowStand()
            #endif
            insetCaster?.removeFromSuperlayer(); insetCaster = nil
            return
        }
        let box = ownBox
        var sizes = precomputedRadii ?? BorderPaint.reduced(BorderPaint.radii(style, in: box), in: box)
        // A default surface's corner where its author wrote none, its shadow cast from it.
        var outline = makeOutline()
        if let r = defaultSurfaceRadius, !writesCorner {
            sizes = BorderPaint.reduced(Array(repeating: CGSize(width: r, height: r), count: 4), in: box)
            outline = BorderPaint.roundedRect(box, sizes, shape: CornerShape(nil))
        }
        let shape = CornerShape(style["corner_shape"])
        let outer = all.filter { !$0.inset }
        #if os(iOS) || os(tvOS)
        let outerHost = outer.isEmpty ? nil : host
        #else
        // A backdrop's layer masks: they cast beside it (`BackdropShadowMac.swift`).
        let outerHost = outer.isEmpty ? nil : outerShadowHost()
        #endif
        if let outerHost {
            let extended = extensionFrame
            #if os(iOS) || os(tvOS)
            if outer.count == 1, direct, cover != nil, extended == nil,
               defaultSurfaceRadius == nil || writesCorner,
               !clipsToBounds, !outerHost.masksToBounds, !hasBoxFilter, style["filter"] == nil {
                shadowCaster?.removeFromSuperlayer(); shadowCaster = nil
                let spec = outer[0]
                let path: CGPath
                if spec.spread == 0 {
                    path = outline
                } else {
                    let grown = box.insetBy(dx: -spec.spread, dy: -spec.spread)
                    if grown.width > 0 && grown.height > 0 {
                        let radii = sizes.map { CGSize(width: BoxShadowSpec.spreadRadius($0.width, spec.spread),
                                                       height: BoxShadowSpec.spreadRadius($0.height, spec.spread)) }
                        path = BorderPaint.roundedRect(grown, radii, shape: shape)
                    } else {
                        path = CGMutablePath()
                    }
                }
                CATransaction.begin(); CATransaction.setDisableActions(true)
                outerHost.shadowPath = path
                if outerHost.shadowColor != spec.color { outerHost.shadowColor = spec.color }
                if outerHost.shadowOffset != spec.offset { outerHost.shadowOffset = spec.offset }
                if outerHost.shadowRadius != spec.blur / 2 { outerHost.shadowRadius = spec.blur / 2 }
                if outerHost.shadowOpacity != 1 { outerHost.shadowOpacity = 1 }
                CATransaction.commit()
                hasOwnBoxShadow = true
            } else {
                clearOwnBoxShadow()
                let caster = shadowCaster ?? ShadowCaster()
                if caster.superlayer !== outerHost { outerHost.insertSublayer(caster, at: 0) }
                shadowCaster = caster
                caster.cast(box: box, outline: outline, shadows: outer.map { spec in
                    guard spec.spread != 0 else { return (outline, spec) }
                    let grown = box.insetBy(dx: -spec.spread, dy: -spec.spread)
                    let radii = sizes.map { CGSize(width: BoxShadowSpec.spreadRadius($0.width, spec.spread),
                                                    height: BoxShadowSpec.spreadRadius($0.height, spec.spread)) }
                    return (grown.width > 0 && grown.height > 0 ? BorderPaint.roundedRect(grown, radii, shape: shape) : CGMutablePath(), spec)
                }, extended: extended, cover: cover)
            }
            #else
            let caster = shadowCaster ?? ShadowCaster()
            if caster.superlayer !== outerHost { outerHost.insertSublayer(caster, at: 0) }
            shadowCaster = caster
            caster.cast(box: box, outline: outline, shadows: outer.map { spec in
                guard spec.spread != 0 else { return (outline, spec) }
                let grown = box.insetBy(dx: -spec.spread, dy: -spec.spread)
                let radii = sizes.map { CGSize(width: BoxShadowSpec.spreadRadius($0.width, spec.spread),
                                                height: BoxShadowSpec.spreadRadius($0.height, spec.spread)) }
                return (grown.width > 0 && grown.height > 0 ? BorderPaint.roundedRect(grown, radii, shape: shape) : CGMutablePath(), spec)
            }, extended: extended, cover: cover)
            alignShadowCasters()
            #endif
        } else {
            #if os(iOS) || os(tvOS)
            clearOwnBoxShadow()
            #endif
            shadowCaster?.removeFromSuperlayer(); shadowCaster = nil
            #if os(macOS)
            removeShadowStand()
            #endif
        }
        let inner = all.filter(\.inset)
        guard let host, !inner.isEmpty else { insetCaster?.removeFromSuperlayer(); insetCaster = nil; return }
        let uniform = number("border_width")
        let w = ["top", "right", "bottom", "left"].map { number("border_width_" + $0, uniform) }
        #if os(macOS)
        let holder = frameHolder?.contentHost.layer
        #else
        let holder: CALayer? = nil
        #endif
        let castBox = holder != nil ? CGRect(origin: .zero, size: box.size) : box
        let padding = CGRect(x: castBox.minX + w[3], y: castBox.minY + w[0], width: max(0, castBox.width - w[1] - w[3]), height: max(0, castBox.height - w[0] - w[2]))
        let padRadii = [CGSize(width: sizes[0].width - w[3], height: sizes[0].height - w[0]),
                        CGSize(width: sizes[1].width - w[1], height: sizes[1].height - w[0]),
                        CGSize(width: sizes[2].width - w[1], height: sizes[2].height - w[2]),
                        CGSize(width: sizes[3].width - w[3], height: sizes[3].height - w[2])]
            .map { CGSize(width: max(0, $0.width), height: max(0, $0.height)) }
        let caster = insetCaster ?? InsetShadowCaster()
        insetCaster = caster
        // Where `insertBoxSublayer` puts it: with the picture, in an extended box's extension picture (LLP 1123 D13).
        // A frame's holder paints the box and moves it, so it holds the caster, under the page (`FrameScaleMac.swift`).
        if let holder {
            if caster.superlayer !== holder { holder.insertSublayer(caster, at: 0) }
        } else if caster.superlayer !== pictureHost {
            insertInsetCaster(caster, into: host)
        }
        caster.cast(box: castBox, padding: BorderPaint.roundedRect(padding, padRadii, shape: shape), shadows: inner.map { spec in
            let hole = padding.insetBy(dx: spec.spread, dy: spec.spread)
            let radii = padRadii.map { CGSize(width: max(0, $0.width - spec.spread), height: max(0, $0.height - spec.spread)) }
            return (hole.width > 0 && hole.height > 0 ? BorderPaint.roundedRect(hole, radii, shape: shape) : CGMutablePath(), spec)
        })
    }

    /// The inset casters over the box's background and gradient, under its
    /// border, image, text and children.
    private func insertInsetCaster(_ caster: CALayer, into host: CALayer) {
        if host === layer { insertBoxSublayer(caster) } else { host.insertSublayer(caster, at: 0) }
    }
}

extension NodeView {
    #if os(iOS) || os(tvOS)
    private typealias ClipBox = PlainView
    #else
    /// The shadow at the node's current size.
    func applyShadow() {
        applyShadow(outline: roundedPath(in: ownBox).cgPath)
    }

    /// The shadow for direct offscreen drawing, before the box. The casting
    /// shape is drawn far off to the left and only its shadow lands here
    /// (`castShadow`), so a spread ring has the shadow's colour.
    func drawCapturedShadow(_ ctx: CGContext) {
        guard Capture.capturing, shadowCaster != nil || insetCaster != nil else { return }
        let box = ownBox
        let outline = roundedPath(in: box).cgPath
        let sizes = BorderPaint.reduced(BorderPaint.radii(style, in: box), in: box)
        let shape = CornerShape(style["corner_shape"])
        // The last first, so the first is on top, as the live casters stack.
        for spec in boxShadows.reversed() where !spec.inset {
            let (x, y, blur) = (spec.offset.width, spec.offset.height, spec.blur)
            let grown = box.insetBy(dx: -spec.spread, dy: -spec.spread)
            let radii = sizes.map { CGSize(width: BoxShadowSpec.spreadRadius($0.width, spec.spread),
                                            height: BoxShadowSpec.spreadRadius($0.height, spec.spread)) }
            let cast = spec.spread == 0 ? outline : BorderPaint.roundedRect(grown, radii, shape: shape)
            let outside = CGMutablePath()
            outside.addRect(box.insetBy(dx: -spec.reach, dy: -spec.reach))
            outside.addPath(outline)
            ctx.saveGState()
            ctx.addPath(outside)
            ctx.clip(using: .evenOdd)
            ctx.castShadow(cast, offset: CGSize(width: x, height: y), blur: blur, color: spec.color, rule: .winding)
            ctx.restoreGState()
        }
    }

    /// The inset shadows into a capture, over the box's paint (LLP 1077 D4):
    /// a frame around the shrunk padding box casts inward, clipped to it.
    func drawCapturedInsetShadow(_ ctx: CGContext) {
        guard Capture.capturing, insetCaster != nil else { return }
        let uniform = number("border_width")
        let w = ["top", "right", "bottom", "left"].map { number("border_width_" + $0, uniform) }
        let box = ownBox
        let padding = CGRect(x: box.minX + w[3], y: box.minY + w[0], width: max(0, box.width - w[1] - w[3]), height: max(0, box.height - w[0] - w[2]))
        let sizes = BorderPaint.reduced(BorderPaint.radii(style, in: box), in: box)
        let shape = CornerShape(style["corner_shape"])
        let padRadii = [CGSize(width: sizes[0].width - w[3], height: sizes[0].height - w[0]),
                        CGSize(width: sizes[1].width - w[1], height: sizes[1].height - w[0]),
                        CGSize(width: sizes[2].width - w[1], height: sizes[2].height - w[2]),
                        CGSize(width: sizes[3].width - w[3], height: sizes[3].height - w[2])]
            .map { CGSize(width: max(0, $0.width), height: max(0, $0.height)) }
        let clip = BorderPaint.roundedRect(padding, padRadii, shape: shape)
        for spec in boxShadows.reversed() where spec.inset {
            let hole = padding.insetBy(dx: spec.spread, dy: spec.spread)
            let frame = CGMutablePath()
            frame.addRect(padding.insetBy(dx: -spec.reach - padding.width, dy: -spec.reach - padding.height))
            if hole.width > 0, hole.height > 0 {
                let radii = padRadii.map { CGSize(width: max(0, $0.width - spec.spread), height: max(0, $0.height - spec.spread)) }
                frame.addPath(BorderPaint.roundedRect(hole, radii, shape: shape))
            }
            ctx.saveGState()
            ctx.addPath(clip)
            ctx.clip()
            ctx.castShadow(frame, offset: spec.offset, blur: spec.blur, color: spec.color, rule: .evenOdd)
            ctx.restoreGState()
        }
    }

    /// Flipped, and never a hit target of its own.
    private final class ClipBox: NSView {
        override var isFlipped: Bool { true }
        override func hitTest(_ point: NSPoint) -> NSView? {
            let hit = raisedHit(super.hitTest(point), point)
            return hit === self ? nil : hit
        }
    }
    #endif

    /// Whether the overflow clips one axis and leaves the other visible
    /// (`clip` beside `visible`, CSS Overflow 3 §3.1).
    var clipsOneAxis: Bool {
        #if os(iOS) || os(tvOS)
        return (overflowFlags & 1) != 0
        #else
        guard kind != "text" else { return false }
        let ox = style["overflow_x"]?.string ?? "visible", oy = style["overflow_y"]?.string ?? "visible"
        return (ox == "clip" && oy == "visible") || (ox == "visible" && oy == "clip")
        #endif
    }

    /// Overflow clips at the padding edge; a one-axis clip has square corners.
    var overflowPaddingBox: CGRect {
        let box = surface?.frame ?? laidOutBox
        let width = number("border_width")
        let top = number("border_width_top", width), right = number("border_width_right", width)
        let bottom = number("border_width_bottom", width), left = number("border_width_left", width)
        return CGRect(x: box.minX + left, y: box.minY + top,
                      width: max(0, box.width - left - right), height: max(0, box.height - top - bottom))
    }

    func oneAxisClipContains(_ point: CGPoint) -> Bool {
        let edge = overflowPaddingBox
        return style["overflow_x"]?.string == "clip"
            ? point.x >= edge.minX && point.x < edge.maxX
            : point.y >= edge.minY && point.y < edge.maxY
    }

    func overflowClipIntersects(_ rect: CGRect) -> Bool {
        guard clipsOneAxis else { return bounds.intersects(rect) }
        let edge = overflowPaddingBox
        return style["overflow_x"]?.string == "clip"
            ? rect.maxX > edge.minX && rect.minX < edge.maxX
            : rect.maxY > edge.minY && rect.minY < edge.maxY
    }

    /// Whether this node declares or currently presents an authored `:focus-visible`
    /// outline or `outline-offset` that may extend outside its border box.
    package var hasFocusOutline: Bool {
        #if os(tvOS)
        false
        #else
        if authoredFocusOutline || style["outline_offset"] != nil { return true }
        guard let look = Self.look("focus_visible", in: style) else { return false }
        #if os(macOS)
        if case .null? = look["outline_style"] { return true }
        #endif
        return look["outline_style"]?.string == "solid" || look["outline_offset"] != nil
        #endif
    }

    #if os(macOS)
    /// Whether `materialContent` holds the node's overflow clip in place of `self`,
    /// so an outward focus outline on the node's own layer stays unclipped while
    /// children keep native material hosting (`OverflowClipTests`).
    package var materialClipsContent: Bool {
        materialContent != nil && overflowClips && !clipsOneAxis && clipBox == nil
            && scroll == nil && overlay == nil && hasFocusOutline
            && (scrollHoldsContent || kind == "button")
    }
    #else
    /// Whether `materialView.contentView` holds the node's overflow clip in place of `self`,
    /// so an outward shadow or focus outline on the node's own layer stays unclipped while
    /// children keep native material hosting (`GlassGroup.swift`, `VibrancyIOS.swift`).
    package var materialClipsContent: Bool {
        materialView != nil && (Materials.glass(materialKind) || blurHostsChildren)
            && overflowClips && !clipsOneAxis && clipBox == nil
            && scrollView == nil && overlay == nil && (shadowColor != nil || hasFocusOutline)
            && (scrollHoldsContent || kind == "button")
    }
    #endif

    /// Keep overflow clipped on the children while an outer shadow or focus outline reaches past the card.
    func syncShadowClip() {
        #if os(macOS)
        if frameHolder != nil { syncFrameClip() }
        let canHoldChildren = materialContent == nil && frameHolder == nil
        #else
        let canHoldChildren = !(materialView != nil && (Materials.glass(materialKind) || blurHostsChildren))
        #endif
        let clipText = kind == "text" && hasFocusOutline && !clipsOneAxis
        syncClipBox(overflowClips && (kind != "text" || clipText) && scroll == nil
                    && (clipsOneAxis || (shadowColor != nil || hasFocusOutline) && canHoldChildren))
        let wasClip = clipsToBounds
        if clipsToBounds != clipsItself { clipsToBounds = clipsItself }
        #if os(macOS)
        var materialClipChanged = false
        if let content = materialContent {
            let clip = materialClipsContent
            if clip && !content.wantsLayer { content.wantsLayer = true }
            if content.clipsToBounds != clip { content.clipsToBounds = clip; materialClipChanged = true }
            if !clip, let contentLayer = content.layer {
                if contentLayer.cornerRadius != 0 { contentLayer.cornerRadius = 0 }
                if contentLayer.mask != nil { contentLayer.mask = nil }
            }
        }
        if clipsToBounds != wasClip || materialClipChanged {
            applyBoxLayer(); applyBoxMask()
            if materialClipChanged { materialContent?.needsDisplay = true }
        }
        #else
        var materialClipChanged = false
        if let content = materialView?.contentView {
            let clip = materialClipsContent
            if content.clipsToBounds != clip { content.clipsToBounds = clip; materialClipChanged = true }
            if !clip {
                if content.layer.cornerRadius != 0 { content.layer.cornerRadius = 0 }
                if content.layer.mask != nil { content.layer.mask = nil }
            }
        }
        if clipsToBounds != wasClip || materialClipChanged || (clipsToBounds && hasOwnBoxShadow) {
            applyBoxLayer()
            if clipsToBounds != wasClip || materialClipChanged { applyBoxMask() }
        }
        #endif
    }

    /// Whether the node's own bounds clip its children: its overflow clips and
    /// no clip box holds them. A scroller drawn past its box by reach (`setReach`),
    /// or with an outward focus outline, leaves the clip to its scroll view where
    /// that holds all it draws (`scrollHoldsContent`, or a scrollable pressable);
    /// the node's own clip would cut off the reached strip or focus ring. A scroll view at the padding box
    /// (`syncScrollPort`) clips all the node holds itself: a second, rounded clip on the node would cost a frame
    /// at a bounce on a 120 Hz iPad (expo/exact#1947).
    package var clipsItself: Bool {
        #if os(iOS) || os(tvOS)
        if let scroll, scrollHoldsContent, scroll.portInset != .zero { return false }
        if scrollView != nil, (scrollHoldsContent || kind == "button"), hasFocusOutline { return false }
        if materialClipsContent { return false }
        if reach != .zero, scrollHoldsContent { return false }
        #else
        if scroll != nil, (scrollHoldsContent || kind == "button"), hasFocusOutline { return false }
        if materialClipsContent { return false }
        if !NSEdgeInsetsEqual(reach, NSEdgeInsetsZero), scrollHoldsContent { return false }
        // A frame's holder clips the page it moves (`FrameScaleMac.swift`).
        if frameHolder != nil { return false }
        #endif
        return overflowClips && clipBox == nil
    }

    /// Whether all that the node's overflow clip holds is in its scroll view: a
    /// container's children, which `syncScroll` moves there, but not a text's
    /// lines or an image's pixels, which the node draws itself. A button is left
    /// out, since a native face draws its title in the node.
    var scrollHoldsContent: Bool { ["view", "scroll", "list"].contains(kind) }

    /// The children into a clipping box of their own, or back out of it, as
    /// a scroll view takes them.
    func syncClipBox(_ wanted: Bool) {
        #if os(iOS) || os(tvOS)
        let scrolls = (overflowFlags & 12) != 0
        #else
        let scrolls = ["overflow_x", "overflow_y"].contains { ["auto", "scroll"].contains(style[$0]?.string ?? "") }
        #endif
        if scrolls { surface?.madeClipBox = false }
        let wanted = wanted || surface?.madeClipBox == true
        let previous = clipBox
        defer {
            if let p = presenter {
                if clipBox != nil && clipsOneAxis { p.oneAxisClips.insert(ObjectIdentifier(self)) }
                else if !p.oneAxisClips.isEmpty { p.oneAxisClips.remove(ObjectIdentifier(self)) }
            }
            placeClipBox()
            if previous !== clipBox {
                applyBoxMask()
                #if os(iOS) || os(tvOS)
                if let sl = symbolLayer {
                    if let box = clipBox { box.layer.addSublayer(sl) } else { insertBoxSublayer(sl) }
                }
                if clipBox == nil, let tl = textLayer, tl.superlayer === layer { insertBoxSublayer(tl) }
                applyBoxLayer()
                presenter?.flats.containerChanged(id)
                #else
                if isParagraph {
                    if textRaster != nil { presentTextRaster() }
                    if let reader = readerParagraph, reader.hasPixels { reader.present(in: self) }
                }
                layoutRowBezel()
                applyBoxLayer()
                #endif
            }
        }
        if wanted, clipBox == nil {
            let box = ClipBox(frame: bounds)
            #if os(iOS) || os(tvOS)
            box.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            #else
            box.autoresizingMask = [.width, .height]
            box.wantsLayer = true
            #endif
            box.clipsToBounds = true
            box.autoresizesSubviews = !clipsOneAxis
            #if os(macOS)
            let holders = [self, clipsOneAxis ? materialContent : nil].compactMap { $0 }
            #else
            let holders = [self, clipsOneAxis ? materialView?.contentView : nil].compactMap { $0 }
            #endif
            let children = holders.flatMap(\.subviews).filter {
                #if os(iOS)
                $0 is NodeView || $0 === metal || $0 === overlay || $0 === web || $0 === video?.platformView || $0 === glassGroupView || $0 === textArea || $0 === symbolView || $0 === field || $0 === searchChrome || $0 === stepper || $0 === textView || (isParagraph && $0 === vibrancyView)
                #elseif os(tvOS)
                $0 is NodeView || $0 === metal || $0 === overlay || $0 === web || $0 === video?.platformView || $0 === glassGroupView || $0 === textArea || $0 === symbolView || $0 === field || $0 === textView
                #else
                $0 is NodeView || $0 === metal || $0 === overlay || $0 === web || $0 === video?.platformView || $0 === glassGroupView || $0 === textAreaScroll || $0 === symbolClip || $0 === field || $0 === stepper
                #endif
            }
            clipBox = box
            GlassGroups.moving(in: self) {
                // The box is in the window before the children move into it,
                // so they never leave it: UIKit cancels the touches of a
                // view that does, and AppKit its first responder.
                addSubview(box)
                for child in children { box.addSubview(child) }
                #if os(iOS) || os(tvOS)
                if textBoxLayer == nil, let ink = textRasterLayer, ink.superlayer === layer {
                    let cast = ink.textCast
                    box.layer.insertSublayer(ink, at: 0)
                    if let cast { box.layer.insertSublayer(cast, below: ink) }
                }
                #endif
            }
        } else if !wanted, let box = clipBox {
            let children = box.subviews
            clipBox = nil
            GlassGroups.moving(in: self) {
                #if os(macOS)
                let target = overlay ?? materialContent ?? self
                #else
                let target = overlay ?? (Materials.glass(materialKind) || blurHostsChildren ? materialView?.contentView : nil) ?? self
                #endif
                for child in children {
                    let own = child === metal || child === overlay || child === web || child === video?.platformView
                    if own { addSubview(child) } else { target.addSubview(child) }
                }
                #if os(iOS) || os(tvOS)
                if textBoxLayer == nil, let ink = textRasterLayer, ink.superlayer === box.layer {
                    let cast = ink.textCast
                    insertBoxSublayer(ink)
                    if let cast { layer.insertSublayer(cast, below: ink) }
                }
                #endif
                box.removeFromSuperview()
            }
        }
    }

    /// Clips `ctx` as `clipBox` clips what it holds, where the node has one: a
    /// one-axis clip square at the box's frame, else the border box's shaped
    /// outline. A picture the node draws of a view the box holds (a canvas's
    /// readback, a web view's capture) stays inside the clip with that view.
    func clipToClipBox(_ ctx: CGContext) {
        guard let box = clipBox else { return }
        ctx.addPath(clipsOneAxis ? CGPath(rect: box.frame, transform: nil)
            : BorderPaint.roundedRect(bounds, cornerSizes(in: bounds), shape: CornerShape(style["corner_shape"])))
        ctx.clip()
    }

    /// Descendant geometry can extend the visible axis without changing this
    /// node's size. Refit each enclosing one-axis clip in the same transaction.
    package func overflowClipGeometryChanged() {
        if let p = presenter, p.oneAxisClips.isEmpty { return }
        var view = superview
        if clipBox != nil, clipsOneAxis { placeClipBox() }
        while let current = view {
            if let node = current as? NodeView, node.clipBox != nil, node.clipsOneAxis { node.placeClipBox() }
            view = current.superview
        }
    }

    /// The visible axis spans the children's actual paint, including nested
    /// overflow, transforms and shadow layers. No constant limits its reach.
    private func placeClipBox() {
        guard let box = clipBox else { return }
        box.autoresizesSubviews = !clipsOneAxis
        if let metal, metal.superview === box, metal.frame != bounds { metal.frame = bounds }
        if let overlay, overlay.superview === box, overlay.frame != bounds { overlay.frame = bounds }
        var reach = bounds
        if clipsOneAxis {
            #if os(macOS)
            typealias View = NSView
            let host = layer
            #else
            typealias View = UIView
            let host: CALayer? = layer
            #endif
            func include(_ rect: CGRect) {
                guard OverflowPaint.finite(rect) else { return }
                reach = reach.union(rect)
            }
            func layers(_ layer: CALayer) {
                if let host, let parent = layer.superlayer {
                    include(parent.convert(OverflowPaint.inParent(OverflowPaint.bounds(layer), of: layer), to: host))
                }
            }
            func views(_ view: View) {
                include(view.convert(view.bounds, to: self))
                // A box's extension paints its own frame; what the platform holds inside it is its own (LLP 1123 D13)
                if view.isBoxExtension { return }
                for child in view.subviews { views(child) }
            }
            // AppKit may not have attached backing layers yet; views still
            // supply their geometry. Non-view layers supply shadows and flat leaves.
            for child in box.subviews { views(child) }
            #if os(macOS)
            for child in box.layer?.sublayers ?? [] { layers(child) }
            #else
            for child in box.layer.sublayers ?? [] { layers(child) }
            #endif
            if (style["overflow_x"]?.string ?? "visible") == "clip" {
                reach.origin.x = overflowPaddingBox.minX; reach.size.width = overflowPaddingBox.width
            } else {
                reach.origin.y = overflowPaddingBox.minY; reach.size.height = overflowPaddingBox.height
            }
        }
        guard box.frame != reach || box.bounds != reach else { return }
        // Moving the clip edge must not resize its children or change their
        // coordinates, even when the visible-axis origin is negative.
        box.frame = reach
        #if os(iOS) || os(tvOS)
        box.bounds = reach
        #else
        box.setBoundsOrigin(reach.origin)
        #endif
    }
}

extension CGContext {
    /// Only the shadow of `path`, at CSS's offset and blur: the shape is
    /// filled far off to the left (outside any clip a caller set) and its
    /// shadow is offset back. Shadow metrics use unflipped base space:
    /// points in an AppKit draw context, pixels in a bitmap context. The Mac's
    /// captures and the agent's `sample` draw shadows so, since Core
    /// Animation's CPU renderer leaves them out.
    func castShadow(_ path: CGPath, offset: CGSize, blur: CGFloat, color: CGColor, rule: CGPathFillRule, scale: CGFloat = 1) {
        let box = path.boundingBoxOfPath
        let away = 2 * (box.width + box.height) + 4 * blur + 1000
        setShadow(offset: CGSize(width: (offset.width + away) * scale, height: -offset.height * scale), blur: blur * scale, color: color)
        var shift = CGAffineTransform(translationX: -away, y: 0)
        if let far = path.copy(using: &shift) { addPath(far) }
        setFillColor(CGColor(gray: 0, alpha: 1))
        fillPath(using: rule)
    }
}
