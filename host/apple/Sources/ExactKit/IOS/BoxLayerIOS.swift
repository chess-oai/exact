// A node's box on UIKit is its layer's properties where Core Animation can
// say it — the background, one corner radius over a mask of corners, one
// border — and a node with nothing else to paint keeps no bitmap. UIKit gives
// every view whose class overrides `draw(_:)` a backing store of its bounds
// times the scale squared, painted or not: a collection's spacer asked for
// gigabytes, and each card of a list carried its own. What Core Animation
// cannot say still draws, through `draw(_:)` as before: borders that differ
// by side, a paragraph without a raster, a
// capture's picture. (The macOS host's `wantsUpdateLayer` split.) An image's
// pixels are a sublayer's contents where its clip is no radius, or one radius
// over a content box that is the whole box: no bitmap of the view's size is painted
// on the main thread for auto or crisp-edges. Pixelated images keep integer
// enlarged tiles for the final composited scale (`PixelatedImage.swift`).
#if os(iOS) || os(tvOS)
import UIKit

/// Every node view's layer. `display` decides whether UIKit allocates a
/// backing store and calls `draw(_:)` at all.
extension CALayer {
    /// The mask its box asks for: a node's own (`NodeLayer.ownMask`), not
    /// the empty one that hides a placed canvas child.
    var boxMask: CALayer? { (self as? NodeLayer).map(\.ownMask) ?? mask }
    /// Its opacity as it shows on screen: 0 for a placed canvas child, which
    /// its surface draws and UIKit does not, as alpha 0 once said.
    package var shownOpacity: Float { (self as? NodeLayer)?.drawnElsewhere == true ? 0 : opacity }
}

final class NodeLayer: CALayer {
    /// A canvas child its surface places and draws (LLP 1014 D5): Core
    /// Animation draws nothing of it, its descendants and shadow included,
    /// through an empty mask, and its opacity stays 1. Below a view at alpha
    /// 0 UIKit stops applying its accessibility rules (the snapshot XCUITest
    /// reads lists a leaf that is no element) and VoiceOver goes no deeper
    /// than one that is not an element, so neither alpha 0 hides it nor an
    /// author's `opacity: 0` (or a fade reaching it) may put it there. The
    /// mask and opacity its writers ask for (`applyBoxMask`, its border's
    /// clip, a filter's hide; the author's opacity, a press, a fade) are kept
    /// aside, `ownMask` and `ownOpacity`, and are back when it is no longer
    /// placed. The surface composites the child as captured, at opacity 1.
    var drawnElsewhere = false {
        didSet {
            guard drawnElsewhere != oldValue else { return }
            super.mask = drawnElsewhere ? CALayer() : keptMask
            super.opacity = drawnElsewhere ? 1 : keptOpacity
        }
    }
    private var keptMask: CALayer?
    private var keptOpacity: Float = 1
    /// The mask its writers asked for, whether or not it is drawn elsewhere.
    var ownMask: CALayer? { drawnElsewhere ? keptMask : super.mask }
    /// The opacity its writers asked for.
    var ownOpacity: Float { drawnElsewhere ? keptOpacity : super.opacity }
    override var mask: CALayer? {
        get { super.mask }
        set { keptMask = newValue; if !drawnElsewhere { super.mask = newValue } }
    }
    override var opacity: Float {
        get { super.opacity }
        set {
            let was = keptOpacity
            keptOpacity = newValue
            if !drawnElsewhere { super.opacity = newValue }
            if !passingWrites, (was < 0.01) != (newValue < 0.01) { (delegate as? NodeView)?.transparencyChanged() }
        }
    }
    private var passingWrites = false
    /// `body`'s writes to the layer's opacity as passing ones, put back by
    /// the time it returns (a filter's raise to 1) or a read ends (its held
    /// motion, `showHeldMotion`): none asks its canvas to list its children
    /// again, as an author's change does (`transparencyChanged`), which
    /// would capture again, and again.
    func passing(_ body: () -> Void) {
        let was = passingWrites
        passingWrites = true
        body()
        passingWrites = was
    }
    /// `body` with the layer as its writers asked for it: a render of the
    /// child itself (its capture, its filter's input), not of the screen.
    func asAsked(_ body: () -> Void) {
        guard drawnElsewhere else { body(); return }
        drawnElsewhere = false
        body()
        drawnElsewhere = true
    }
    /// How many times `display()` has drawn the backing store. Core Animation
    /// redraws a store in place, keeping its object, so `Shadow` tells a
    /// redraw by this count.
    var displayGeneration: UInt64 = 0
    override func display() {
        guard let node = delegate as? NodeView else { super.display(); displayGeneration &+= 1; return }
        // Give a child left alone at depth 0 its depth back once a box layer joins, after Core Animation's layout
        defer { node.settleAlone() }
        node.applyBoxLayer()
        node.applyImageLayer()
        node.applyGradientLayer()
        // What allows an extension can change with no new outsets, as an image drawn into the box's own backing store
        // arrives (LLP 1123 D13)
        node.applyExtension()
        node.boxLayerDisplayed = true
        if node.drawsPaint { super.display(); displayGeneration &+= 1; return }
        contents = nil
        node.drewFallbackText = false
        if node.isParagraph {
            // Text's pixels are the raster layer's; this one keeps none, and
            // the Numerals capability, which drew it on one line, lets go.
            if node.hasContentTransition { NumeralLink.installed?.hide(node) }
            let scale = max(1, node.window?.screen.scale ?? node.traitCollection.displayScale)
            if !node.textRasterSettled || node.textRasterScale != scale {
                if node.presenter?.textIsVisible(node) == true {
                    node.presenter?.textRasters.ensure(node, urgent: true)
                } else if node.textRasterScale != scale && node.textRasterSettled {
                    node.textRasterKey = nil
                    node.presenter?.requestTextPublication()
                }
            }
            if node.textRasterFailed && node.textRasterKey != nil && node.textRasterNamespaceCurrent { super.display(); displayGeneration &+= 1; return }
        }
        node.repaintThrough()
        if node.presenter?.views[node.id] === node { node.firstDraw?.drawn() }
    }
}

/// A layer for part of a node's box (an image's fitted rectangle, a
/// paragraph's text): its place changes in the animation context of the view
/// it is in, as a subview's frame would, by that view's own
/// `action(for:forKey:)`; nothing else of it animates.
open class BoxPartLayer: CALayer {
    override open func action(forKey event: String) -> CAAction? {
        guard ["bounds", "position"].contains(event) else { return NSNull() }
        var ancestor = superlayer
        while let layer = ancestor {
            if let view = layer.delegate as? UIView { return view.action(for: self, forKey: event) ?? NSNull() }
            ancestor = layer.superlayer
        }
        return NSNull()
    }
}

private final class NodeImageLayer: BoxPartLayer {
    private(set) var appliedRendering: String?
    private(set) var appliedHDR = false
    private(set) var appliedHeadroom: Float = 0
    private(set) var appliedLimit: String?
    /// The pixels' sampling filter and dynamic range, written where they differ from what the layer last took, or
    /// always when `fresh`: every writer comes here, so what the layer records is what it has
    func sample(rendering: String?, hdr: Bool, headroom: Float, limit: String?, fresh: Bool = false) {
        if fresh || appliedRendering != rendering {
            RasterGeometry.filter(self, rendering: rendering)
            appliedRendering = rendering
        }
        if fresh || appliedHDR != hdr || appliedHeadroom != headroom || appliedLimit != limit {
            applyDynamicRange(hdr: hdr, headroom: headroom, limit: limit)
            (appliedHDR, appliedHeadroom, appliedLimit) = (hdr, headroom, limit)
        }
    }
}

extension NodeView {
    /// Paint only `draw(_:)` makes: a box Core Animation cannot say, an
    /// image's pixels no sublayer shows, a capture's picture, a paragraph
    /// with no raster.
    var drawsPaint: Bool {
        if boxDrawn || (kind == "image" && !hasSymbol && raster != nil && imageLayer == nil) { return true }
        if (Capture.drawsCanvases && kind == "canvas") || (Capture.capturing && Capture.web[id] != nil) { return true }
        return isParagraph && !canRasterText
    }

    /// The whole fitted bitmap sits inside a clip layer. UIKit animates both
    /// rectangles together, preserving the natural aspect even when decoding
    /// rounded the bitmap’s pixel dimensions. The clip carries a radius only
    /// when it is the whole content and border box, or no corner is rounded.
    ///
    /// A `-exact-tint-color` draws (LLP 1011 §4): a mask layer would say it, but a
    /// canvas's capture (`render(in:)`) drops masks and would show the tint's
    /// whole rectangle, so the template is `draw(_:)`'s, from the same pixels.
    package func applyImageLayer() {
        if kind != "image", imageLayer == nil { return }
        if ImageLink.pixelated?.apply(self) == true { return }
        if ImageLink.pixelated?.owns(imageLayer) == true { imageLayer?.removeFromSuperlayer(); imageLayer = nil }
        guard !cssVisibilityHidden, style["image_rendering"]?.string != "pixelated", kind == "image", !hasSymbol, style["tint_color"] == nil, let bitmap = raster?.image ?? flightLook?.stand?.image else {
            imageLayer?.removeFromSuperlayer(); imageLayer = nil; return
        }
        if let look = flightLook {
            guard let crop = RasterGeometry.crop(look.image, to: look.contentClip ?? ownBox, flipped: true) else {
                imageLayer?.removeFromSuperlayer(); imageLayer = nil; return
            }
            CATransaction.begin(); CATransaction.setDisableActions(true)
            defer { CATransaction.commit() }
            let l = (imageLayer as? NodeImageLayer) ?? NodeImageLayer()
            let mounted = l.superlayer === pictureHost
            if !mounted { imageLayer = l; insertBoxSublayer(l) }
            l.sublayers?.forEach { $0.removeFromSuperlayer() }
            l.frame = crop.shown
            l.contentsRect = crop.unit
            l.contentsGravity = .resize
            let frame = ImageLink.animated?.frame(for: self) ?? bitmap.image
            if (l.contents as AnyObject?) !== frame { l.contents = frame }
            l.sample(rendering: style["image_rendering"]?.string, hdr: bitmap.isHDR, headroom: bitmap.headroom,
                     limit: style["dynamic_range_limit"]?.string, fresh: !mounted)
            l.cornerRadius = 0
            l.masksToBounds = false
            return
        }
        let content = drawnContentBox()
        let fit = style["object_fit"]?.string ?? "fill"
        let rect = RasterGeometry.rect(natural: bitmap.naturalSize, content: content, fit: fit, position: style["object_position"]?.array)
        let pixels = ImageLink.animated?.frame(for: self) ?? bitmap.image
        let shown = rect.intersection(content)
        let hasRadius = style["border_radius"] != nil || style["border_radius_top_left"] != nil
            || style["border_radius_top_right"] != nil || style["border_radius_bottom_right"] != nil
            || style["border_radius_bottom_left"] != nil
        var radius: CGFloat = 0
        var corners: CACornerMask = []
        let fits: Bool
        let paintBox = ownBox
        if hasRadius {
            let sizes = cornerSizes(in: paintBox)
            let r0 = sizes[0].width, r1 = sizes[1].width, r2 = sizes[2].width, r3 = sizes[3].width
            radius = max(max(r0, r1), max(r2, r3))
            let oneRadius = sizes.allSatisfy { abs($0.width - $0.height) < 0.01 }
                && (r0 == 0 || abs(r0 - radius) < 0.01) && (r1 == 0 || abs(r1 - radius) < 0.01)
                && (r2 == 0 || abs(r2 - radius) < 0.01) && (r3 == 0 || abs(r3 - radius) < 0.01)
                && radius <= min(paintBox.width, paintBox.height) / 2 + 0.01
            let shape = CornerShape(style["corner_shape"])
            let box = laidOutBox
            let entire = abs(content.minX - box.minX) < 0.01 && abs(content.minY - box.minY) < 0.01
                && abs(content.maxX - box.maxX) < 0.01 && abs(content.maxY - box.maxY) < 0.01
            fits = radius == 0 || (oneRadius && entire && (shape == nil || shape?.isAppleContinuous == true))
            if r0 > 0 { corners.insert(.layerMinXMinYCorner) }
            if r1 > 0 { corners.insert(.layerMaxXMinYCorner) }
            if r2 > 0 { corners.insert(.layerMaxXMaxYCorner) }
            if r3 > 0 { corners.insert(.layerMinXMaxYCorner) }
        } else {
            fits = true
        }
        // Rounded, the clip is the whole drawn box, whose corners round the
        // fitted image wherever it reaches them: a `contain` image a hair
        // narrower than its box (an author's ratio, a decoded bitmap's whole
        // pixels) is clipped as a `cover` one is, not drawn on the main thread.
        let clip = radius > 0 ? paintBox : shown
        guard fits, !shown.isNull, !shown.isEmpty, rect.width > 0, rect.height > 0 else {
            imageLayer?.removeFromSuperlayer(); imageLayer = nil
            return
        }
        let rendering = style["image_rendering"]?.string
        let limit = style["dynamic_range_limit"]?.string
        let fitted = rect.offsetBy(dx: -clip.minX, dy: -clip.minY)
        let gravity = positionCentred ? Self.heldGravity[fit] : nil
        let holds = gravity.map { $0 == .resize || Self.naturalAspect(pixels, bitmap.naturalSize) } ?? false
        if let existing = imageLayer as? NodeImageLayer, existing.superlayer === pictureHost,
           existing.frame == clip, existing.cornerRadius == radius, existing.cornerCurve == layer.cornerCurve,
           (radius == 0 || existing.maskedCorners == corners) {
            // A flight's look samples a crop of the pixels (`contentsRect`), which a landed picture leaves
            if holds, let gravity, existing.sublayers?.isEmpty != false, existing.contentsRect == CGRect(x: 0, y: 0, width: 1, height: 1),
               existing.contentsGravity == gravity, (existing.contents as AnyObject?) === pixels,
               existing.masksToBounds == (gravity == .resizeAspectFill || radius > 0),
               existing.appliedRendering == rendering, existing.appliedHDR == bitmap.isHDR,
               existing.appliedHeadroom == bitmap.headroom, existing.appliedLimit == limit {
                return
            }
            if !holds, let whole = existing.sublayers?.first as? NodeImageLayer,
               whole.frame == fitted, (whole.contents as AnyObject?) === pixels, existing.masksToBounds,
               whole.appliedRendering == rendering, whole.appliedHDR == bitmap.isHDR,
               whole.appliedHeadroom == bitmap.headroom, whole.appliedLimit == limit {
                return
            }
        }
        let l = (imageLayer as? NodeImageLayer) ?? NodeImageLayer()
        let mounted = l.superlayer === pictureHost
        // Whether the picture's moves take the caller's animation (`BoxPartLayer`)
        let animates = mounted && !CATransaction.disableActions()
        CATransaction.begin()
        CATransaction.setDisableActions(!animates)
        defer { CATransaction.commit() }
        if !mounted {
            // Where `draw(_:)` paints it: under the border and the children.
            imageLayer = l
            insertBoxSublayer(l)
        }
        // Where its gravity says the fit, the clip holds the pixels itself, as a `UIImageView`'s layer holds its image
        // (LLP 1171 D25): one layer fewer for the render server to prepare in every frame, and the gravity follows the
        // clip through UIKit's animated resize.
        let picture = l.sublayers?.first as? NodeImageLayer
        // The clip takes the pixels from a fitted picture only once neither moves: a pass that moves the picture, or
        // the clip around it, or seeds one from the clip, in the caller's animation, looks again when the move ends
        let moves = picture.map { l.frame != clip || $0.frame != fitted } ?? (l.contents != nil && !holds)
        if animates, moves, Presenter.animationMayBeOpen { CATransaction.setCompletionBlock { [weak self] in self?.applyImageLayer() } }
        if l.frame != clip { l.frame = clip }
        if l.cornerRadius != radius { l.cornerRadius = radius }
        if l.cornerCurve != layer.cornerCurve { l.cornerCurve = layer.cornerCurve }
        if radius > 0, l.maskedCorners != corners { l.maskedCorners = corners }
        if holds, let gravity {
            // A fitted picture moving to its centred place, or in a moving clip, shows the current pixels meanwhile
            if let picture, picture.contents != nil {
                if picture.frame != fitted { picture.frame = fitted }
                CATransaction.setDisableActions(true)
                showFitted(pixels, bitmap, rendering: rendering, limit: limit, in: picture)
                if Self.moving(l) || Self.moving(picture) { return }
            }
            CATransaction.setDisableActions(true)
            l.sublayers?.forEach { $0.removeFromSuperlayer() }
            if l.contentsGravity != gravity { l.contentsGravity = gravity }
            // All of the pixels, where a flight showed part of them
            let unit = CGRect(x: 0, y: 0, width: 1, height: 1)
            if l.contentsRect != unit { l.contentsRect = unit }
            if (l.contents as AnyObject?) !== pixels { l.contents = pixels }
            l.sample(rendering: rendering, hdr: bitmap.isHDR, headroom: bitmap.headroom, limit: limit, fresh: !mounted)
            // A `cover` image overflows the clip, and a radius rounds it; a `fill` or `contain` one fills it exactly
            let clips = gravity == .resizeAspectFill || radius > 0
            if l.masksToBounds != clips { l.masksToBounds = clips }
            return
        }
        let whole = picture ?? NodeImageLayer()
        if whole.superlayer !== l {
            l.addSublayer(whole)
            CATransaction.setDisableActions(true)
            // Taken from the clip, the fitted picture starts where the clip showed the pixels, as presented, and moves
            // to its place in the caller's animation
            if let held = l.contents, CFGetTypeID(held as CFTypeRef) == CGImage.typeID, let shown = l.presentation()?.bounds.size {
                let pixels = held as! CGImage, outgoing = Self.heldGravity.first { $0.value == l.contentsGravity }?.key ?? "fill"
                whole.frame = RasterGeometry.rect(natural: CGSize(width: pixels.width, height: pixels.height), content: CGRect(origin: .zero, size: shown), fit: outgoing)
                CATransaction.setDisableActions(!animates)
            }
        }
        if whole.frame != fitted { whole.frame = fitted }
        CATransaction.setDisableActions(true)
        if l.contents != nil { l.contents = nil }
        l.sample(rendering: l.appliedRendering, hdr: false, headroom: 0, limit: nil)
        let unit = CGRect(x: 0, y: 0, width: 1, height: 1)
        if l.contentsRect != unit { l.contentsRect = unit }
        showFitted(pixels, bitmap, rendering: rendering, limit: limit, in: whole)
        if !l.masksToBounds { l.masksToBounds = true }
    }

    /// The pixels' dynamic range for `limit` at once, through the image layer's one writer where it is one
    func applyImageRange(_ bitmap: any ImageBitmap, limit: String?) {
        guard let layer = imageContentLayer else { return }
        if let pixels = layer as? NodeImageLayer {
            pixels.sample(rendering: pixels.appliedRendering, hdr: bitmap.isHDR, headroom: bitmap.headroom, limit: limit)
        } else {
            layer.applyDynamicRange(hdr: bitmap.isHDR, headroom: bitmap.headroom, limit: limit)
        }
    }

    /// Whether UIKit is moving or resizing `layer` (`BoxPartLayer`)
    private static func moving(_ layer: CALayer) -> Bool {
        layer.animationKeys()?.contains { $0.hasPrefix("position") || $0.hasPrefix("bounds") } == true
    }

    /// The fitted picture's pixels, stretched to its frame, with the image's sampling and range
    private func showFitted(_ pixels: CGImage, _ bitmap: any ImageBitmap, rendering: String?, limit: String?, in whole: NodeImageLayer) {
        if whole.contentsGravity != .resize { whole.contentsGravity = .resize }
        if (whole.contents as AnyObject?) !== pixels { whole.contents = pixels }
        whole.sample(rendering: rendering, hdr: bitmap.isHDR, headroom: bitmap.headroom, limit: limit)
    }

    /// The fits Core Animation's gravity says, centred, as a `UIImageView`'s content modes place an image.
    private static let heldGravity: [String: CALayerContentsGravity] = ["fill": .resize, "contain": .resizeAspect, "cover": .resizeAspectFill]

    /// Whether `object-position` centres the image at any box size, as the gravity does through UIKit's animated
    /// resize: unwritten, or 50 % on both axes, as a percentage with no length (a `calc()` is not taken to centre).
    private var positionCentred: Bool {
        guard let position = style["object_position"]?.array else { return true }
        return position.count == 2 && position.allSatisfy {
            guard case .object(let o) = $0, o["pct"]?.number == 50 else { return false }
            return o.keys.allSatisfy { $0 == "pct" || $0 == "px" } && (o["px"]?.number ?? 0) == 0
        }
    }

    /// Whether the decoded pixels keep the natural aspect, which `contain` and `cover` fit by
    /// (https://www.w3.org/TR/css-images-3/#the-object-fit) and the gravity takes from the pixels. Decoding at the box's
    /// size rounds each side to a whole pixel, which keeps it only where the rounding comes out even; elsewhere the
    /// fitted picture stretches the whole bitmap to the natural aspect.
    private static func naturalAspect(_ pixels: CGImage, _ natural: CGSize) -> Bool {
        let a = CGFloat(pixels.width) * natural.height, b = CGFloat(pixels.height) * natural.width
        return abs(a - b) <= 1e-9 * max(a, b)
    }

    /// A `background-image` gradient (LLP 1066) as a sublayer under
    /// everything else the layer holds — over the box's fill, under its
    /// border and children — clipped to its corners. A view that paints through
    /// `draw(_:)` paints the gradient there instead, in the same place —
    /// unless it is `background-attachment: fixed` (`gradientLayered`).
    func applyGradientLayer() {
        if style["background_image"] == nil, boxGradient == nil, boxPattern == nil { return }
        applyGradientPattern()
        let fixed = gradientLayered
        guard !cssVisibilityHidden, !drawsPaint || fixed, surface == nil, let gradient = GradientLink.gradient(style["background_image"], tint: gradientTint), !gradient.needsDrawing else {
            boxGradient?.removeFromSuperlayer(); boxGradient = nil
            presenter?.noteFixedGradient(self, fixed: false)
            return
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        let g = boxGradient ?? CAGradientLayer()
        boxGradient = g
        let paintBox = ownBox
        if g.superlayer !== pictureHost { insertBoxSublayer(g) }
        if g.frame != paintBox { g.frame = paintBox }
        if drawsPaint || (layer.cornerRadius == 0 && cornerRadii(in: paintBox).contains { $0 > 0 }) {
            // Over the shaped box: its outline, whatever its corners.
            let outline = (g.mask as? CAShapeLayer) ?? CAShapeLayer()
            let path = roundedPath(in: g.bounds).cgPath
            if outline.path != path { outline.path = path }
            if g.mask !== outline { g.mask = outline }
            if g.cornerRadius != 0 { g.cornerRadius = 0 }
            if g.masksToBounds { g.masksToBounds = false }
        } else {
            if g.mask != nil { g.mask = nil }
            if g.cornerRadius != layer.cornerRadius { g.cornerRadius = layer.cornerRadius }
            if g.maskedCorners != layer.maskedCorners { g.maskedCorners = layer.maskedCorners }
            if g.cornerCurve != layer.cornerCurve { g.cornerCurve = layer.cornerCurve }
            if g.masksToBounds != (layer.cornerRadius > 0) { g.masksToBounds = layer.cornerRadius > 0 }
        }
        gradient.apply(g, bounds: paintBox, box: gradientBox, dark: drawsDark, limit: style["dynamic_range_limit"]?.string)
        aimedGradient = nil
        presenter?.noteFixedGradient(self, fixed: fixed)
    }

    /// Repeating linear gradients as patterns Core Animation tiles
    /// (`GradientPatternLayer`, #661), where the gradient layer goes and
    /// clipped as it is. When `draw(_:)` paints the box, it paints them
    /// instead.
    func applyGradientPattern() {
        let layers = GradientLink.layers(style["background_image"], tint: gradientTint)
        guard !cssVisibilityHidden, !drawsPaint, surface == nil, gradientPatterned(layers) else {
            boxPattern?.removeFromSuperlayer(); boxPattern = nil
            return
        }
        guard let p = boxPattern ?? GradientLink.makePattern?() else { return }
        let mounted = p.superlayer === pictureHost
        CATransaction.begin()
        CATransaction.setDisableActions(!mounted || CATransaction.disableActions())
        defer { CATransaction.commit() }
        if !mounted { boxPattern = p; insertBoxSublayer(p) }
        let paintBox = ownBox
        if layer.cornerRadius == 0 && cornerRadii(in: paintBox).contains(where: { $0 > 0 }) {
            let outline = (p.mask as? CAShapeLayer) ?? CAShapeLayer()
            let path = roundedPath(in: CGRect(origin: .zero, size: paintBox.size)).cgPath
            if outline.path != path { outline.path = path }
            if p.mask !== outline { p.mask = outline }
            if p.cornerRadius != 0 { p.cornerRadius = 0 }
            if p.masksToBounds { p.masksToBounds = false }
        } else {
            if p.mask != nil { p.mask = nil }
            if p.cornerRadius != layer.cornerRadius { p.cornerRadius = layer.cornerRadius }
            if p.maskedCorners != layer.maskedCorners { p.maskedCorners = layer.maskedCorners }
            if p.cornerCurve != layer.cornerCurve { p.cornerCurve = layer.cornerCurve }
            // Each gradient's layer is turned and overhangs the box.
            if !p.masksToBounds { p.masksToBounds = true }
        }
        p.show(layers, bounds: paintBox, box: gradientBox, dark: drawsDark, scale: window?.screen.scale ?? contentScaleFactor)
    }

    /// `background-attachment: fixed` (LLP 1066 D7) on iOS is always the
    /// gradient layer: anything above the node scrolling re-aims it
    /// (`reaimFixedGradient`), a few points set on a layer, where a drawn
    /// gradient would repaint the box every frame. Over a box painted by
    /// `draw(_:)`, the gradient layer is masked to the outline. It composites
    /// above the drawn fill and, currently, above a drawn border.
    /// Several layers, a conic or repeating one, or another
    /// `background-clip` draw as before, unfixed.
    var gradientLayered: Bool { gradientFixed && !gradientDraws && backgroundClip == "border-box" }

    /// The viewport in this view's coordinates: the gradient box of a
    /// fixed gradient.
    var fixedGradientPort: CGRect? {
        guard let port = presenter?.viewport, window != nil else { return nil }
        return port.convert(port.pageBounds, to: self) // the page's area, not the bands it is drawn past
    }

    /// The fixed gradient aimed again at where the viewport now is. Every
    /// batch and every scroll frame re-aims each one on screen: one whose
    /// box is where it was is left alone, and one that only moved keeps
    /// its colours (parsing the gradient and making its stops was most of
    /// a fling frame's re-aim).
    func reaimFixedGradient(inTransaction: Bool = false, visibleOnly: Bool = false) {
        guard let g = boxGradient, let source = style["background_image"] else { return }
        let bounds = ownBox, box = gradientBox
        if visibleOnly, !bounds.isEmpty, !box.isEmpty, !bounds.intersects(box.insetBy(dx: -box.width, dy: -box.height)) { return }
        let dark = drawsDark
        let tint = source.namesTint ? gradientTint : nil
        let last = aimedGradient.flatMap { $0.layer === g && $0.source == source && $0.dark == dark && $0.tint == tint ? $0 : nil }
        if let last, last.bounds == bounds, last.box == box { return }
        guard let gradient = last?.gradient ?? GradientLink.gradient(source, tint: gradientTint) else { return }
        let stops = last?.stops ?? gradient.stops(dark: dark, dense: true)
        if !inTransaction { CATransaction.begin(); CATransaction.setDisableActions(true) }
        gradient.apply(g, bounds: bounds, box: box, dark: dark, limit: style["dynamic_range_limit"]?.string, stops: stops)
        if !inTransaction { CATransaction.commit() }
        aimedGradient = AimedGradient(layer: g, source: source, dark: dark, bounds: bounds, box: box, tint: tint, gradient: gradient, stops: stops)
    }

    /// CSS paints a positive border in whole device pixels, at least one.
    func devicePixels(_ width: CGFloat) -> CGFloat {
        guard width > 0 else { return 0 }
        let scale = window?.screen.scale ?? contentScaleFactor
        return max(1, (width * scale + 0.001).rounded(.down)) / scale
    }

    private static let borderWidthKeys = ["border_width_top", "border_width_right", "border_width_bottom", "border_width_left"]
    private static let borderColorKeys = ["border_color_top", "border_color_right", "border_color_bottom", "border_color_left"]
    private static let borderStyleKeys = ["border_style_top", "border_style_right", "border_style_bottom", "border_style_left"]

    /// The box onto the layer, or `boxDrawn` when `draw(_:)` must paint it.
    /// The web's box: background and border inside the border box, a
    /// uniform border following the curve, the radius clipping children only
    /// where the overflow clips.
    package func applyBoxLayer() {
        let progressTrack = kind == "control" && props["type"] == "progress" && props["value"] != nil
        let authored = presenter?.segments.control(of: id) == nil && !groundIsSheets && !groundIsSplitColumns && !groundIsSessionCanvas && !progressTrack ? cgColor("background_color") : nil
        let ground = authored == nil ? fieldGround : nil
        let background = authored ?? ground
        let fill = background.flatMap { $0.alpha > 0 ? $0 : nil }
        let uniform = number("border_width")
        let w0 = devicePixels(number(Self.borderWidthKeys[0], uniform))
        let w1 = devicePixels(number(Self.borderWidthKeys[1], uniform))
        let w2 = devicePixels(number(Self.borderWidthKeys[2], uniform))
        let w3 = devicePixels(number(Self.borderWidthKeys[3], uniform))
        let anyBorder = w0 > 0 || w1 > 0 || w2 > 0 || w3 > 0
        // Fast path for plain boxes (text, unstyled flex containers): no fill,
        // border, gradient, radius, shadow, clip box, extension or prior layer paint.
        if fill == nil, ground == nil, !anyBorder, style["background_image"] == nil, style["box_shadow"] == nil,
           style["border_radius"] == nil, style["border_radius_top_left"] == nil, style["border_radius_top_right"] == nil,
           style["border_radius_bottom_right"] == nil, style["border_radius_bottom_left"] == nil,
           style["corner_shape"] == nil,
           shadowCaster == nil, !hasOwnBoxShadow, insetCaster == nil, groupedShadowCard == nil, defaultSurfaceShadow == nil,
           boxBorder == nil, boxFill == nil, clipBox == nil, !materialClipsContent, boxExtension == nil, extras?.lentFill == nil,
           vibrancyView == nil, flightLook == nil,
           layer.backgroundColor == nil, layer.borderWidth == 0, layer.cornerRadius == 0 {
            boxDrawn = false
            boxResizeDisplay = false
            if style["mask_image"] != nil || clipPath != nil || materialView != nil || hasBoxFilter || ownMask != nil || BoxMaskState.existing(self) != nil {
                syncEllipticalClip()
            }
            applyColorRanges()
            return
        }
        let paintBox = ownBox
        let coveredPastOwn = hasCoverPastOwn
        defer {
            // A radius that is not a length in points (a percentage, a calculation) resolves against the box's size
            let sizedRadius = [style["border_radius"], style["border_radius_top_left"], style["border_radius_top_right"],
                               style["border_radius_bottom_right"], style["border_radius_bottom_left"]].contains { $0 != nil && $0?.number == nil }
            boxResizeDisplay = boxDrawn || boxGradient != nil || boxPattern != nil || boxBorder is CAShapeLayer || boxFill != nil
                || shadowCaster != nil || insetCaster != nil || hasOwnBoxShadow || groupedShadowCard != nil || defaultSurfaceShadow != nil
                || boxExtension != nil || extras?.lentFill != nil || scroll != nil || style["background_image"] != nil
                || style["box_shadow"] != nil || style["corner_shape"] != nil || sizedRadius || coveredPastOwn
            syncEllipticalClip(); applyColorRanges()
        }
        let c0: CGColor?, c1: CGColor?, c2: CGColor?, c3: CGColor?
        if anyBorder {
            let top = color(Self.borderColorKeys[0], .clear)
            c0 = top.cgColor
            c1 = color(Self.borderColorKeys[1], top).cgColor
            c2 = color(Self.borderColorKeys[2], top).cgColor
            c3 = color(Self.borderColorKeys[3], top).cgColor
        } else {
            c0 = nil; c1 = nil; c2 = nil; c3 = nil
        }
        let width = w0
        let oneBorder = w0 == w1 && w0 == w2 && w0 == w3 && (!anyBorder || (c0 == c1 && c0 == c2 && c0 == c3))
        // One radius over the corners that have one; CSS's reduction first,
        // and Core Animation's own limit (half the shorter side) not reached.
        let hasRadius = style["border_radius"] != nil || style["border_radius_top_left"] != nil
            || style["border_radius_top_right"] != nil || style["border_radius_bottom_right"] != nil
            || style["border_radius_bottom_left"] != nil
        let r0: CGFloat, r1: CGFloat, r2: CGFloat, r3: CGFloat
        let radius: CGFloat, oneRadius: Bool
        let cornerSizesCached: [CGSize]?
        if hasRadius {
            let sizes = cornerSizes(in: paintBox)
            cornerSizesCached = sizes
            r0 = sizes[0].width; r1 = sizes[1].width; r2 = sizes[2].width; r3 = sizes[3].width
            radius = max(max(r0, r1), max(r2, r3))
            oneRadius = sizes.allSatisfy { abs($0.width - $0.height) < 0.01 }
                && (r0 == 0 || abs(r0 - radius) < 0.01) && (r1 == 0 || abs(r1 - radius) < 0.01)
                && (r2 == 0 || abs(r2 - radius) < 0.01) && (r3 == 0 || abs(r3 - radius) < 0.01)
                && radius <= min(paintBox.width, paintBox.height) / 2 + 0.01
        } else {
            cornerSizesCached = nil
            r0 = 0; r1 = 0; r2 = 0; r3 = 0; radius = 0; oneRadius = true
        }
        let gradient = style["background_image"] != nil
        // A `corner-shape` the layer cannot say draws (LLP 1077 D1); Apple's
        // continuous curve over one radius is the layer's `cornerCurve`.
        let shape = style["corner_shape"] != nil ? CornerShape(style["corner_shape"]) : nil
        let continuous = shape?.isAppleContinuous == true && oneRadius
        let curve: CALayerCornerCurve = continuous ? .continuous : .circular
        // A layout transition's size shows the surface on its own layer.
        let away = surface != nil
        // A border that draws is under the children, as the web paints it,
        // unless none can reach it: they are clipped, scrolled, or painted
        // through a surface. Then it is the layer's own, which Core Animation
        // paints over the sublayers (never on `layer` while ancestor cover expands `bounds`).
        let own = !coveredPastOwn && (clipsToBounds || clipBox != nil || materialClipsContent || scrollView != nil || groupedOwner || overlay != nil)
        // Sides in one colour that differ only in width, square-cornered and
        // under the children (a row's `border-bottom` separator): each side
        // a rectangle of one shape layer. Where two sides meet, the web's
        // mitred join is that same colour, so their union paints the same,
        // and the view keeps no backing store of its size for a hairline.
        var patterned = false
        var sideColor: CGColor? = nil
        var sameSideColor = true
        if anyBorder {
            let isPattern = { (i: Int) -> Bool in
                guard let s = self.style[Self.borderStyleKeys[i]]?.string else { return false }
                return s == "dotted" || s == "dashed"
            }
            if w0 > 0 { patterned = patterned || isPattern(0); sideColor = c0 }
            if w1 > 0 { patterned = patterned || isPattern(1); if let sc = sideColor { if c1 != sc { sameSideColor = false } } else { sideColor = c1 } }
            if w2 > 0 { patterned = patterned || isPattern(2); if let sc = sideColor { if c2 != sc { sameSideColor = false } } else { sideColor = c2 } }
            if w3 > 0 { patterned = patterned || isPattern(3); if let sc = sideColor { if c3 != sc { sameSideColor = false } } else { sideColor = c3 } }
        }
        let edges = !patterned && !oneBorder && !own && radius == 0 && sameSideColor
        var corners: CACornerMask = []
        if r0 > 0 { corners.insert(.layerMinXMinYCorner) }
        if r1 > 0 { corners.insert(.layerMaxXMinYCorner) }
        if r2 > 0 { corners.insert(.layerMaxXMaxYCorner) }
        if r3 > 0 { corners.insert(.layerMinXMaxYCorner) }
        let partialCorners = radius > 0 && corners != [.layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner]
        // `CALayer.render(in:)` ignores `maskedCorners`, so a filtered box with partial corners and a border or
        // `clipBox` paints its fill and border as shape paths instead of a layer radius.
        let shapedRadii = (!oneRadius || (hasBoxFilter && partialCorners && (anyBorder || clipBox != nil))) && shape == nil && oneBorder
        // Sublayers sit above a backing store. A shaped fill must draw with
        // content painted there, or it covers the image or text.
        let paintsContent = (kind == "image" && !hasSymbol && raster != nil) || (isParagraph && !canRasterText)
            || (Capture.drawsCanvases && kind == "canvas") || (Capture.capturing && Capture.web[id] != nil)
        boxDrawn = !away && ((shapedRadii && paintsContent) || patterned || !((oneBorder || edges) && (oneRadius || shapedRadii) && (shape == nil || continuous)) || gradientDraws || backgroundClip != "border-box") && (fill != nil || gradient || anyBorder)
        let onLayer = !boxDrawn
        var cornerRadius = onLayer && oneRadius && !shapedRadii && (shape == nil || continuous) ? radius : 0
        // The design's Field under a field's own bezel: on the bezel's corners.
        if ground != nil, onLayer, cornerRadius == 0, !isCellField {
            cornerRadius = FieldChromeCache.textareaRadius
            corners = [.layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner]
        }
        let border = !onLayer || away || cssVisibilityHidden ? nil : edges ? sideColor : width > 0 ? c0 : nil
        // A vibrant fill is its vibrancy view's (`VibrancyIOS.swift`).
        let bg = onLayer && !away && !cssVisibilityHidden && (vibrancyView == nil || isParagraph) ? fill : nil
        // A backing store (`paintsContent`) paints under sublayers, so a sublayer fill would cover it.
        let cover = bg.flatMap { $0.alpha >= 1 && !gradient && !paintsContent && backgroundClip == "border-box" && !anyBorder
            && materialView == nil && glassBody == nil && extras?.lentFill == nil && !animatesBackground && flightLook == nil ? $0 : nil }
        applyShadow(outline: BorderPaint.roundedRect(paintBox, cornerSizesCached ?? [CGSize](repeating: .zero, count: 4), shape: shape ?? CornerShape(nil)),
                    radii: cornerSizesCached, cover: cover,
                    direct: !coveredPastOwn && cover != nil && ground == nil && !shapedRadii && vibrancyView == nil && boxExtension == nil)
        let animateGeometry = !CATransaction.disableActions()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        if let box = clipBox?.layer ?? (materialClipsContent ? materialView?.contentView.layer : nil) {
            box.cornerRadius = clipsOneAxis ? 0 : cornerRadius
            box.maskedCorners = corners
            box.cornerCurve = curve
        }
        if layer.cornerCurve != curve { layer.cornerCurve = curve }
        syncScrollCorner()
        let picture = boxExtension?.picture?.layer
        let plainFill = shapedRadii ? nil : bg
        let sublayerFill = shapedRadii || coveredPastOwn
        applyBoxFill(sublayerFill && extras?.lentFill == nil && picture == nil ? bg : nil,
                     in: paintBox, cornerRadius: cornerRadius, maskedCorners: corners, cornerCurve: curve, shaped: shapedRadii,
                     animateGeometry: animateGeometry)
        let layerFill = coveredPastOwn ? nil : plainFill
        if let lent = extras?.lentFill {
            // Lent to a menu's stand-in: the current fill and outline go on
            // the sublayer it draws, the layer's own and an extension's
            // picture stay clear.
            if layer.backgroundColor != nil { layer.backgroundColor = nil }
            if picture?.backgroundColor != nil { picture?.backgroundColor = nil }
            #if os(iOS)
            lent.frame = paintBox
            lent.path = (LiftTarget.rounded(self) ?? UIBezierPath(rect: lent.bounds)).cgPath
            #endif
            if lent.fillColor != plainFill { lent.fillColor = plainFill }
        } else if let picture {
            // Mirrored past the border box (LLP 1123 D13): the fill is the picture's, which the extension mirrors
            if layer.backgroundColor != nil { layer.backgroundColor = nil }
            if picture.backgroundColor != plainFill { picture.backgroundColor = plainFill }
        } else if layer.backgroundColor != layerFill { layer.backgroundColor = layerFill }
        // A flight interpolates the radius itself (LLP 1013.000 D4).
        let layerRadius = coveredPastOwn ? 0 : cornerRadius
        if flightLook == nil, layer.cornerRadius != layerRadius { layer.cornerRadius = layerRadius }
        if let v = vibrancyView, !isParagraph {
            v.layer.cornerRadius = cornerRadius
            v.layer.maskedCorners = corners
            v.clipsToBounds = cornerRadius > 0
        }
        if layerRadius > 0, layer.maskedCorners != corners { layer.maskedCorners = corners }
        if let picture {
            picture.cornerRadius = cornerRadius; picture.maskedCorners = corners; picture.cornerCurve = curve
        } else if let strip = boxExtension?.view as? ExtensionStrip {
            // Before iOS 26 only the colour extends (LLP 1123 D13)
            strip.colour = bg
        }
        // Hide the strip while a layout transition's surface paints the box, its border with its picture (LLP 1123 D13),
        // the picture's own layers (an image) back on the box meanwhile (`pictureHost`)
        if let view = boxExtension?.view, view.isHidden != away {
            view.isHidden = away
            for l in pictureLayers { insertBoxSublayer(l) }
            keepSurfaceUnder()
        }
        let ownWidth = own && !shapedRadii && border != nil ? width : 0
        if layer.borderWidth != ownWidth { layer.borderWidth = ownWidth }
        if ownWidth > 0, layer.borderColor != border { layer.borderColor = border }
        guard let border, !own || shapedRadii else { boxBorder?.removeFromSuperlayer(); boxBorder = nil; return }
        let shapeBorder = edges || shapedRadii
        if let old = boxBorder, (old is CAShapeLayer) != shapeBorder { old.removeFromSuperlayer(); boxBorder = nil }
        let b = boxBorder ?? (shapeBorder ? CAShapeLayer() : BoxPartLayer())
        let borderMounted = b.superlayer === layer
        if !borderMounted {
            boxBorder = b
            insertBoxSublayer(b)
        }
        if b.frame != paintBox {
            if borderMounted && animateGeometry && !shapeBorder {
                CATransaction.begin()
                CATransaction.setDisableActions(false)
                b.frame = paintBox
                CATransaction.commit()
            } else {
                b.frame = paintBox
            }
        }
        if let shape = b as? CAShapeLayer {
            let local = b.bounds
            if shapedRadii {
                let path = roundedPath(in: local).cgPath.mutableCopy()!
                let inner = local.insetBy(dx: width, dy: width)
                if inner.width > 0, inner.height > 0 {
                    let sizes = BorderPaint.contentRadii(cornerSizes(in: local), outer: local, inner: inner)
                    path.addPath(BorderPaint.roundedRect(inner, sizes))
                }
                if shape.path != path { shape.path = path }
                shape.fillRule = .evenOdd
                if shape.fillColor != border { shape.fillColor = border }
                return
            }
            shape.fillRule = .nonZero
            let (w, h) = (local.width, local.height)
            let path = CGMutablePath()
            if w0 > 0, w > 0 { path.addRect(CGRect(x: 0, y: 0, width: w, height: w0)) }
            if w1 > 0, h > 0 { path.addRect(CGRect(x: w - w1, y: 0, width: w1, height: h)) }
            if w2 > 0, w > 0 { path.addRect(CGRect(x: 0, y: h - w2, width: w, height: w2)) }
            if w3 > 0, h > 0 { path.addRect(CGRect(x: 0, y: 0, width: w3, height: h)) }
            if shape.path != path { shape.path = path }
            if shape.fillColor != border { shape.fillColor = border }
            return
        }
        if b.cornerRadius != cornerRadius { b.cornerRadius = cornerRadius }
        if b.maskedCorners != corners { b.maskedCorners = corners }
        if b.cornerCurve != curve { b.cornerCurve = curve }
        if b.borderWidth != width { b.borderWidth = width }
        if b.borderColor != border { b.borderColor = border }
    }
}
extension NodeView {
    /// The box's sublayers keep CSS's paint order, all under the children:
    /// a fill lent to a menu's stand-in (where the layer's own fill paints),
    /// shadow, fill, gradient, pattern, inset shadow, image, border, column
    /// rules, symbol, text — whichever of them joins first (as `Mac/BoxLayerMac.swift`).
    package func insertBoxSublayer(_ l: CALayer) {
        let host = pictureLayers.contains { $0 === l } ? pictureHost : layer
        let text = textLayer
        let order: [CALayer?] = [extras?.lentFill, shadowCaster, boxFill, boxGradient, boxPattern, insetCaster, imageLayer, boxBorder, columnRulesLayer, symbolLayer, text]
        guard let rank = order.firstIndex(where: { $0 === l }) else { return }
        if l !== symbolLayer && l !== text {
            let z: CGFloat = host === layer ? boxDecorationDepth : 0
            if l.zPosition != z { l.zPosition = z; Shadow.active?.rank(l, z) }
        }
        if let below = order[..<rank].reversed().compactMap({ $0 }).first(where: { $0.superlayer === host }) {
            host.insertSublayer(l, above: below)
        } else {
            host.insertSublayer(l, at: 0)
        }
        // A late raster must sit above the material's whole branch so the
        // effect never treats the paragraph's ink as part of its backdrop.
        if let text, l === text, l.superlayer === layer,
           let material = glassSlot ?? materialView, material.superview === self {
            var backdrop = material.layer
            while let parent = backdrop.superlayer, parent !== host { backdrop = parent }
            if let layers = host.sublayers, let ink = layers.firstIndex(where: { $0 === l }),
               let effect = layers.firstIndex(where: { $0 === backdrop }), ink < effect {
                if let view = textView, view.superview === self {
                    insertSubview(view, aboveSubview: material)
                } else {
                    host.insertSublayer(l, above: backdrop)
                }
            }
        }
    }

    /// Where the box's picture paints, its fill, gradients, inset shadow and an image's picture: the extension's
    /// content view while it is mirrored past its border box (LLP 1123 D13) and no layout transition's surface paints
    /// the box, else its own layer.
    package var pictureHost: CALayer { surface == nil ? boxExtension?.picture?.layer ?? layer : layer }

    /// The layers of the box's picture that exist now (`pictureHost`).
    package var pictureLayers: [CALayer] { [boxFill, boxGradient, boxPattern, insetCaster, imageLayer].compactMap { $0 } }
}

extension NodeView: BoxDecorationHost {
    func syncBoxDecorationDepth(_ z: CGFloat) {
        let layers: [CALayer?] = [extras?.lentFill, shadowCaster, boxFill, boxGradient, boxPattern, insetCaster, imageLayer, boxBorder, columnRulesLayer]
        for l in layers.compactMap({ $0 }) where l.superlayer === layer {
            if l.zPosition != z { l.zPosition = z; Shadow.active?.rank(l, z) }
        }
    }
}

extension UIView {
    /// Inserts `child` at subview index `index` without placing its layer beneath
    /// non-view box sublayers (`insertSubview(_:at:)` counts every sublayer).
    func placeChildView(_ child: UIView, at index: Int, current: [UIView]) {
        if index > 0, index - 1 < current.count, current[index - 1] !== child {
            insertSubview(child, aboveSubview: current[index - 1])
        } else if let next = current.dropFirst(index).first(where: { $0 !== child }) {
            insertSubview(child, belowSubview: next)
        } else {
            addSubview(child)
        }
    }
}
#endif
