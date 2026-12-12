// A node's box on AppKit is its layer's properties where Core Animation can
// say it, as on UIKit (`IOS/BoxLayerIOS.swift`): the background, one corner
// radius over a mask of corners, one border, a gradient sublayer, an image's
// pixels as a sublayer's contents. Such a view answers `wantsUpdateLayer`,
// so AppKit gives it no backing store and never calls `draw(_:)`: the live
// row's 48 waveform bars, a card's border, a pill's fill were each a bitmap
// painted on the main thread at every commit that touched them. What Core
// Animation cannot say still draws through `draw(_:)`: borders that differ by
// side in colour or width (unless square and one colour), radii that differ
// by corner, a radius past half the shorter side, a tinted or unevenly
// clipped image, a paragraph without a raster, a canvas or a web view.
#if os(macOS)
import AppKit

extension NodeView {
    var materialPaintsBorder: Bool { let p = boxPlan; return !p.own || p.drawn }

    /// Borders share the material's paint pass so its fill cannot cover them.
    func drawBoxBorder() {
        guard !cssVisibilityHidden, surface == nil, let ctx = NSGraphicsContext.current?.cgContext else { return }
        let uniform = number("border_width")
        let sides = ["top", "right", "bottom", "left"]
        let widths = sides.map { devicePixels(number("border_width_" + $0, uniform)) }
        let top = color("border_color_top", .clear)
        let colors = sides.map { color("border_color_" + $0, top).cgColor }
        let styles = sides.map { style["border_style_" + $0]?.string ?? "solid" }
        let box = ownBox
        BorderPaint.paint(ctx, box: box, widths: widths, colors: colors, radii: BorderPaint.radii(style, in: box), styles: styles, shape: CornerShape(style["corner_shape"]))
    }

    /// A node whose box can ride its layer: not a paragraph (its raster and
    /// its own drawing hold the box), a canvas or a web view (drawn views).
    var layerBoxEligible: Bool {
        kind != "text" && readerParagraph == nil && kind != "canvas" && kind != "iframe"
    }

    /// Whether `draw(_:)` must paint the box: the decision `applyBoxLayer`
    /// acts on, with no side effect, so `wantsUpdateLayer` can ask it.
    var boxNeedsDraw: Bool { hasBoxPaint && boxPlan.drawn }

    /// Repainting a layer-backed box on a window move is only needed when
    /// the backing scale or dark appearance differs from the last paint.
    func syncWindowPaintCache(_ win: NSWindow) {
        guard layerBoxEligible && hasBoxPaint else { return }
        let scale = win.backingScaleFactor, dark = drawsDark
        if layerPaintCache == nil || lastPaintScale != scale || lastPaintDark != dark {
            lastPaintScale = scale; lastPaintDark = dark
            layerPaintCache = nil; needsDisplay = true
        }
    }

    /// Skip redundant text and box invalidation when AppKit notifies a view
    /// moved between superviews within the same window at unchanged scale and
    /// color space (such as a rebound table row moving into a new cell).
    func backingPropertiesChanged() -> Bool {
        guard let win = window else { return lastBackingProps.scale == 0 }
        let scale = win.backingScaleFactor * (presenter?.viewport.magnification ?? 1)
        let layerScale = layer?.contentsScale ?? 0
        let colorSpace = win.colorSpace
        if lastBackingProps.scale > 0, lastBackingProps.scale == scale,
           lastBackingProps.layerScale == layerScale, lastBackingProps.colorSpace == colorSpace {
            return false
        }
        lastBackingProps = (scale, layerScale, colorSpace)
        return true
    }

    /// Paint only `draw(_:)` makes (outside a capture).
    var drawsPaint: Bool {
        if let cached = layerPaintCache { return cached }
        let paints = boxNeedsDraw || (kind == "image" && !hasSymbolLeaf && raster != nil && imagePlan == nil)
        layerPaintCache = paints
        return paints
    }

    private struct BoxPlan {
        var drawn = false
        var fill: CGColor?
        var radius: CGFloat = 0
        var corners: CACornerMask = []
        var oneRadius = true
        var partialCorners = false
        var widths: [CGFloat] = [0, 0, 0, 0]
        var colors: [CGColor] = []
        var oneBorder = true
        var edges = false
        var sideColor: CGColor?
        var own = false
        /// Apple's continuous curve over one radius (LLP 1077 D1).
        var curve: CALayerCornerCurve = .circular
        /// A shape only a path says: the layer keeps no radius of its own.
        var shaped = false
        /// The box's radius where its scroll view's clip follows it (`syncScrollCorner`), 0 where it clips square.
        var scrollRadius: CGFloat = 0
    }

    /// Core Animation's corner mask names corners in the layer's own space;
    /// a node's layer is flipped (y down) as the view is, and iOS's names
    /// then mean the same corners.
    private func cornerMask(_ radii: [CGFloat]) -> CACornerMask {
        let flipped = layer?.contentsAreFlipped() ?? true
        let masks: [CACornerMask] = flipped
            ? [.layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner]
            : [.layerMinXMaxYCorner, .layerMaxXMaxYCorner, .layerMaxXMinYCorner, .layerMinXMinYCorner]
        var corners: CACornerMask = []
        for (r, mask) in zip(radii, masks) where r > 0 { corners.insert(mask) }
        return corners
    }

    private static let borderWidthKeys = ["border_width_top", "border_width_right", "border_width_bottom", "border_width_left"]
    private static let borderColorKeys = ["border_color_top", "border_color_right", "border_color_bottom", "border_color_left"]
    private static let borderStyleKeys = ["border_style_top", "border_style_right", "border_style_bottom", "border_style_left"]

    private var boxPlan: BoxPlan {
        var p = BoxPlan()
        // Most nodes paint nothing and clip nothing: nothing to read.
        guard hasBoxPaint || clipsToBounds || clipBox != nil || materialClipsContent || scroll != nil else { return p }
        // CGColors straight from the rows: an NSColor's `cgColor` is made
        // anew on each call, and this runs for every repaint.
        // In a sheet, the window's background is the sheet's own ground, which AppKit draws (SheetsMac.swift).
        p.fill = materialContent != nil || standsOnSheetGround || standsOnSplitGround || standsOnPanelGround ? nil : (cgColor("background_color") ?? fieldGround).flatMap { $0.alpha > 0 ? $0 : nil }
        let uniform = number("border_width")
        let w0 = devicePixels(number(Self.borderWidthKeys[0], uniform))
        let w1 = devicePixels(number(Self.borderWidthKeys[1], uniform))
        let w2 = devicePixels(number(Self.borderWidthKeys[2], uniform))
        let w3 = devicePixels(number(Self.borderWidthKeys[3], uniform))
        p.widths = [w0, w1, w2, w3]
        let anyBorder = w0 > 0 || w1 > 0 || w2 > 0 || w3 > 0
        if anyBorder {
            let top = cgColor(Self.borderColorKeys[0])
            let fallback = top ?? CGColor(gray: 0, alpha: 0)
            p.colors = [
                fallback,
                cgColor(Self.borderColorKeys[1]) ?? fallback,
                cgColor(Self.borderColorKeys[2]) ?? fallback,
                cgColor(Self.borderColorKeys[3]) ?? fallback,
            ]
        } else {
            p.colors = Array(repeating: CGColor(gray: 0, alpha: 0), count: 4)
        }
        // @ref LLP 1104 D6 — a focused field whose ring Exact draws
        // (`showFieldFocus`): its border two points wide in the focus colour,
        // on whichever path paints it.
        if fieldFocused {
            var ring = CGColor(gray: 0, alpha: 1)
            effectiveAppearance.performAsCurrentDrawingAppearance {
                ring = NSColor.keyboardFocusIndicatorColor.withAlphaComponent(1).cgColor
            }
            let minRing = devicePixels(2)
            p.widths = p.widths.map { max($0, minRing) }
            p.colors = Array(repeating: ring, count: 4)
        }
        let width = p.widths[0]
        p.oneBorder = p.widths.allSatisfy { $0 == width } && (width == 0 || p.colors.allSatisfy { $0 == p.colors[0] })
        // One radius over the corners that have one; CSS's reduction first,
        // and Core Animation's own limit (half the shorter side) not reached.
        let box = ownBox
        let radii = cornerRadii(in: box)
        p.radius = radii.max() ?? 0
        p.oneRadius = cornerSizes(in: box).allSatisfy { abs($0.width - $0.height) < 0.01 } && radii.allSatisfy { $0 == 0 || abs($0 - p.radius) < 0.01 }
            && p.radius <= min(box.width, box.height) / 2 + 0.01
        p.corners = cornerMask(radii)
        p.partialCorners = p.radius > 0 && radii.contains(0)
        let gradient = style["background_image"] != nil
        // A `corner-shape` the layer cannot say draws (LLP 1077 D1).
        let shape = CornerShape(style["corner_shape"])
        let continuous = shape?.isAppleContinuous == true && p.oneRadius
        p.curve = continuous ? .continuous : .circular
        p.shaped = shape != nil && !continuous
        // A border under the children unless none can reach it (clipped,
        // scrolled, or painted through a surface): then the layer's own,
        // which Core Animation paints over the sublayers.
        p.own = clipsToBounds || clipBox != nil || materialClipsContent || scroll != nil || overlay != nil
        // Square sides in one colour that differ only in width (a row's
        // `border-bottom` separator) are rectangles of one shape layer.
        let drawn = p.widths.indices.filter { p.widths[$0] > 0 }
        let patterned = drawn.contains {
            let s = style[Self.borderStyleKeys[$0]]?.string
            return s == "dotted" || s == "dashed"
        }
        p.sideColor = drawn.first.map { p.colors[$0] }
        p.edges = !patterned && !p.oneBorder && !p.own && radii.allSatisfy { $0 == 0 } && drawn.allSatisfy { p.colors[$0] == p.sideColor }
        // A layout transition's size shows the surface on its own layer.
        let away = surface != nil
        p.drawn = !away && (patterned || !((p.oneBorder || p.edges) && p.oneRadius && (shape == nil || continuous)) || gradientDraws || backgroundClip != "border-box") && (p.fill != nil || gradient || p.widths.contains { $0 > 0 })
        // All four corners: `CALayer.render`, which a capture uses, ignores `maskedCorners`.
        p.scrollRadius = scroll != nil && !clipsItself && p.oneRadius && !p.shaped && !p.partialCorners ? p.radius : 0
        // A border over the children needs the backing layer's own radius,
        // and AppKit makes a backing layer's radius clip: where the node
        // does not clip, a rounded one draws.
        if p.own && !clipsToBounds && p.radius > 0 && p.widths.contains(where: { $0 > 0 }) { p.drawn = !away }
        // An image whose picture `draw(_:)` paints into the layer's contents
        // draws its fill there too, under the picture: a rounded fill that
        // does not clip is a sublayer, which would cover the contents.
        let layerRadius = clipsToBounds && p.oneRadius && !p.shaped && !p.partialCorners ? p.radius : 0
        if kind == "image", p.fill != nil, p.radius > 0, layerRadius == 0, !hasSymbolLeaf, raster != nil, imagePlan == nil { p.drawn = !away }
        return p
    }

    /// Whether direct offscreen drawing also includes the box's layer paint.
    /// Gradients, inset shadows and drawn images need their fill drawn with
    /// them so their ink stays above it.
    var captureShowsLayerPaint: Bool {
        guard layerBoxEligible, hasBoxPaint, insetCaster == nil, style["background_image"] == nil, !(capturesPixels && boxFill != nil) else { return false }
        let p = boxPlan
        let all: CACornerMask = [.layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner]
        return !p.drawn && (p.radius == 0 || (p.corners == all && p.curve == .circular))
    }

    /// The box's background colour as its picture paints it, which the extension's strip takes before macOS 26 (LLP
    /// 1123 D13).
    var pictureFill: CGColor? { boxPlan.fill }

    /// The box onto the layer, or nothing on it when `draw(_:)` paints it.
    /// The web's box: background and border inside the border box, a
    /// uniform border following the curve, the radius clipping children
    /// only where the overflow clips.
    package func applyBoxLayer() {
        var plan: BoxPlan?
        defer { syncEllipticalClip(); syncScrollCorner(plan: plan); applyColorRanges() }
        // The extension first, so the picture paints where it now goes (LLP 1123 D13, `ExtensionMac.swift`)
        updateExtension()
        guard layerBoxEligible else { applyClipOnly(); return }
        let p = boxPlan
        plan = p
        applyBoxLayer(p)
        // An image's answer also depends on its pixels' layer, set at paint.
        layerPaintCache = kind == "image" ? nil : hasBoxPaint && p.drawn
    }

    private func applyBoxLayer(_ p: BoxPlan) {
        guard let layer else { return }
        let onLayer = !p.drawn
        let away = surface != nil
        let border = (materialContent != nil && !p.own) || !onLayer || away || cssVisibilityHidden ? nil : p.edges ? p.sideColor : p.widths[0] > 0 ? p.colors[0] : nil
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        if let box = clipBox?.layer ?? (materialClipsContent ? materialContent?.layer : nil) {
            let clipRadius = p.oneRadius && !p.shaped && !p.partialCorners && !clipsOneAxis ? p.radius : 0
            if box.cornerRadius != clipRadius { box.cornerRadius = clipRadius }
            if clipRadius > 0, box.maskedCorners != p.corners { box.maskedCorners = p.corners }
            if box.cornerCurve != p.curve { box.cornerCurve = p.curve }
        }
        // AppKit makes a backing layer's corner radius clip its sublayers
        // (setting one sets `masksToBounds`), so the backing layer carries a
        // radius only where the overflow clips; a rounded box that does not
        // clip fills a sublayer of its own under the children.
        let coverPastOwn = hasCoverPastOwn
        let paintBox = ownBox
        let layerRadius = clipsToBounds && !coverPastOwn && p.oneRadius && !p.shaped && !p.partialCorners ? p.radius : 0
        // A flight interpolates the radius itself (LLP 1013.000 D4).
        if flightLook == nil, layer.cornerRadius != layerRadius { layer.cornerRadius = layerRadius }
        if layerRadius > 0, layer.maskedCorners != p.corners { layer.maskedCorners = p.corners }
        if layer.cornerCurve != p.curve { layer.cornerCurve = p.curve }
        let fill = onLayer && !away && !cssVisibilityHidden ? p.fill : nil
        // An extended box's picture paints in its extension, at the border box (LLP 1123 D13);
        // a covering ancestor paints its own fill only in `ownBox`, leaving the cover strip clear.
        let host = pictureHost ?? layer
        let fillsSublayer = fill != nil && ((p.radius > 0 && layerRadius == 0) || (host === layer && coverPastOwn))
        let bg = fillsSublayer ? nil : fill
        let box = host === layer ? paintBox : host.bounds
        if host !== layer, layer.backgroundColor != nil { layer.backgroundColor = nil }
        if host.backgroundColor != bg { host.backgroundColor = bg }
        if fillsSublayer, let fill {
            // CALayer.render ignores maskedCorners. A path preserves the same
            // outline in the window and in a filtered ancestor's picture.
            if let old = boxFill, (old is CAShapeLayer) != p.partialCorners { old.removeFromSuperlayer(); boxFill = nil }
            let f = boxFill ?? (p.partialCorners ? CAShapeLayer() : CALayer())
            boxFill = f
            if f.superlayer !== host { insertBoxSublayer(f) }
            if f.frame != box { f.frame = box }
            if let shape = f as? CAShapeLayer {
                let local = CGRect(origin: .zero, size: box.size)
                shape.path = BorderPaint.roundedRect(local, cornerSizes(in: local), shape: CornerShape(style["corner_shape"]))
                shape.fillColor = fill
            } else {
                if f.backgroundColor != fill { f.backgroundColor = fill }
                if f.cornerRadius != p.radius { f.cornerRadius = p.radius }
            }
            if f.maskedCorners != p.corners { f.maskedCorners = p.corners }
            if f.cornerCurve != p.curve { f.cornerCurve = p.curve }
        } else if let f = boxFill { f.removeFromSuperlayer(); boxFill = nil }
        let cornerRadius = p.oneRadius ? p.radius : 0
        let ownWidth = p.own && !p.partialCorners && !coverPastOwn && border != nil ? p.widths[0] : 0
        if layer.borderWidth != ownWidth { layer.borderWidth = ownWidth }
        if ownWidth > 0, layer.borderColor != border { layer.borderColor = border }
        guard let border, !p.own || p.partialCorners || coverPastOwn else { boxBorder?.removeFromSuperlayer(); boxBorder = nil; return }
        if let old = boxBorder, (old is CAShapeLayer) != (p.edges || p.partialCorners) { old.removeFromSuperlayer(); boxBorder = nil }
        let b = boxBorder ?? ((p.edges || p.partialCorners) ? CAShapeLayer() : CALayer())
        boxBorder = b
        if b.superlayer !== layer { insertBoxSublayer(b) }
        if b.frame != paintBox { b.frame = paintBox }
        if let shape = b as? CAShapeLayer, p.partialCorners {
            let width = p.widths[0], cornerShape = CornerShape(style["corner_shape"])
            let local = CGRect(origin: .zero, size: paintBox.size)
            let outerRadii = cornerSizes(in: local)
            let inner = CGRect(x: width, y: width,
                width: max(0, local.width - 2 * width), height: max(0, local.height - 2 * width))
            let innerRadii = BorderPaint.reduced(outerRadii.map {
                CGSize(width: max(0, $0.width - width), height: max(0, $0.height - width))
            }, in: inner)
            let path = BorderPaint.roundedRect(local, outerRadii, shape: cornerShape)
            path.addPath(BorderPaint.roundedRect(inner, innerRadii, shape: cornerShape))
            shape.path = path; shape.fillRule = .evenOdd; shape.fillColor = border
            return
        }
        if let shape = b as? CAShapeLayer {
            let (w, h) = (paintBox.width, paintBox.height)
            let path = CGMutablePath()
            // The layer is flipped as the view is: y grows down.
            let d = p.widths
            for rect in [CGRect(x: 0, y: 0, width: w, height: d[0]),
                         CGRect(x: w - d[1], y: 0, width: d[1], height: h),
                         CGRect(x: 0, y: h - d[2], width: w, height: d[2]),
                         CGRect(x: 0, y: 0, width: d[3], height: h)] where rect.width > 0 && rect.height > 0 {
                path.addRect(rect)
            }
            if shape.path != path { shape.path = path }
            if shape.fillColor != border { shape.fillColor = border }
            return
        }
        if b.cornerRadius != cornerRadius { b.cornerRadius = cornerRadius }
        if b.maskedCorners != p.corners { b.maskedCorners = p.corners }
        if b.cornerCurve != p.curve { b.cornerCurve = p.curve }
        if b.borderWidth != p.widths[0] { b.borderWidth = p.widths[0] }
        if b.borderColor != border { b.borderColor = border }
    }

    /// As on UIKit (`Backdrop.swift`): a scroller's children are its scroll view's document's, so the scroll view
    /// takes the corner that clips them, a painted menu's panel's while the panel is there, else its author's corners
    /// at the padding edge. With no border and one circular or Apple-continuous radius on all four corners
    /// (`BoxPlan.scrollRadius`), that edge is the scroll view's bounds and its layer's radius says it. With a border,
    /// partial, differing or elliptical corners, or another `corner-shape`, the scroll view masks its layer with the
    /// padding edge (`ChainingScrollView.clip(toPaddingEdge:inset:)`), so a translucent border shows the box's ground
    /// and not the children. The scroll view stays the node's own subview, at the border box. A layout transition's
    /// surface masks the scroll view itself until it ends (`Surface.swift`).
    func syncScrollCorner() { syncScrollCorner(plan: nil) }

    private func syncScrollCorner(plan: BoxPlan?) {
        guard let scroll else { return }
        var radius: CGFloat = 0, curve = CALayerCornerCurve.circular, widths: [CGFloat] = [0, 0, 0, 0], edge: CGPath?
        let box = laidOutBox
        if materialView != nil, paintedMenuRadius != nil {
            radius = effectiveCornerSizes(in: box).first?.width ?? 0
        } else if NSEdgeInsetsEqual(reach, NSEdgeInsetsZero) {
            let p = plan ?? boxPlan
            let sizes = cornerSizes(in: box)
            let borderWidths = p.widths
            if borderWidths.contains(where: { $0 > 0 }) {
                widths = borderWidths
                let inner = CGRect(x: widths[3], y: widths[0], width: max(0, box.width - widths[1] - widths[3]),
                                   height: max(0, box.height - widths[0] - widths[2]))
                // Each radius less the borders beside it. No radius of a layer the size of the border box is that curve.
                edge = BorderPaint.roundedRect(inner, BorderPaint.contentRadii(sizes, outer: box, inner: inner),
                                               shape: CornerShape(style["corner_shape"]))
            } else if !clipsItself, sizes.contains(where: { $0.width > 0 && $0.height > 0 }) {
                if p.scrollRadius > 0 {
                    radius = p.scrollRadius
                    curve = p.curve
                } else {
                    edge = BorderPaint.roundedRect(box, sizes, shape: CornerShape(style["corner_shape"]))
                }
            }
        }
        let inset = NSEdgeInsets(top: widths[0], left: widths[3], bottom: widths[2], right: widths[1])
        if surface != nil {
            scroll.clipInsets = inset
            return
        }
        scroll.clip(toPaddingEdge: edge, inset: inset)
        guard radius > 0 || (scroll.layer?.cornerRadius ?? 0) > 0 else { return }
        scroll.wantsLayer = true
        scroll.layer?.cornerRadius = radius
        scroll.layer?.cornerCurve = curve
        if radius > 0 { scroll.layer?.masksToBounds = true }
    }

    /// A paragraph, canvas or web view paints its box in `draw(_:)`; its
    /// layer carries only the clip's radius, reduced as CSS reduces it.
    private func applyClipOnly() {
        let clipLayer = clipBox?.layer ?? (materialClipsContent ? materialContent?.layer : nil)
        guard let l = clipLayer ?? layer else { return }
        let box = ownBox
        let radii = cornerSizes(in: box)
        // A frame's holder clips the page it moves, in the node's place (`FrameScaleMac.swift`).
        // When `clipView` is active (`hasBoxFilter && overflowClips && shadowColor != nil`),
        // overflow clipping sits on `clipView.layer` so `holder.layer` stays unclipped for outer shadows.
        let holder = frameHolder
        let holderClip = holder?.clipView?.layer ?? holder?.layer
        let clips = (clipsToBounds || clipLayer != nil || (holder != nil && overflowClips)) && !clipsOneAxis
        let first = radii[0]
        let circular = radii.allSatisfy { abs($0.width - $0.height) < 0.01 && abs($0.width - first.width) < 0.01 }
            && first.width <= min(box.width, box.height) / 2 + 0.01
        let shape = CornerShape(style["corner_shape"])
        let continuous = shape?.isAppleContinuous == true && circular
        let shaped = shape != nil && !continuous
        let radius = clips && circular && !shaped ? first.width : 0
        let curve: CALayerCornerCurve = continuous ? .continuous : .circular
        let nodeRadius = holder == nil ? radius : 0
        let nodeCurve: CALayerCornerCurve = holder == nil ? curve : .circular
        if l.cornerRadius != nodeRadius { l.cornerRadius = nodeRadius }
        if l.cornerCurve != nodeCurve { l.cornerCurve = nodeCurve }
        if clipLayer != nil, let host = layer, host.cornerRadius != 0 { host.cornerRadius = 0 }
        if let holder {
            if holder.clipView != nil, let hl = holder.layer {
                if hl.cornerRadius != 0 { hl.cornerRadius = 0 }
                if hl.cornerCurve != .circular { hl.cornerCurve = .circular }
                if hl.masksToBounds { hl.masksToBounds = false }
            }
            if let holderClipLayer = holderClip {
                if holderClipLayer.cornerRadius != radius { holderClipLayer.cornerRadius = radius }
                if holderClipLayer.cornerCurve != curve { holderClipLayer.cornerCurve = curve }
                if holderClipLayer.masksToBounds != clips { holderClipLayer.masksToBounds = clips }
            }
        }
        if let stand = backdropStand {
            let standRadius = circular && !shaped ? first.width : 0
            if stand.cornerRadius != standRadius { stand.cornerRadius = standRadius }
            if stand.cornerCurve != curve { stand.cornerCurve = curve }
            if !stand.masksToBounds { stand.masksToBounds = true }
        }
    }

    /// A `background-image` gradient as a sublayer under everything else the
    /// layer holds, with the box's one radius; a box `draw(_:)` paints
    /// paints its gradient there instead.
    private func applyGradientLayer(_ p: BoxPlan) {
        applyGradientPattern(p)
        guard materialContent == nil, let layer, layerBoxEligible, !(hasBoxPaint && p.drawn), surface == nil, !cssVisibilityHidden, let gradient = GradientLink.gradient(style["background_image"], tint: gradientTint), !gradient.needsDrawing else {
            boxGradient?.removeFromSuperlayer(); boxGradient = nil; return
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        let g = boxGradient ?? CAGradientLayer()
        boxGradient = g
        let host = pictureHost ?? layer
        let box = host === layer ? ownBox : host.bounds
        let local = CGRect(origin: .zero, size: box.size)
        if g.superlayer !== host { insertBoxSublayer(g) }
        if g.frame != box { g.frame = box }
        let radius = p.radius
        let round = radius > 0 && p.oneRadius && !p.partialCorners
        if g.cornerRadius != (round ? radius : 0) { g.cornerRadius = round ? radius : 0 }
        if round, g.maskedCorners != p.corners { g.maskedCorners = p.corners }
        if g.cornerCurve != p.curve { g.cornerCurve = p.curve }
        if g.masksToBounds != round { g.masksToBounds = round }
        g.mask = p.partialCorners ? ClipPath.mask(BorderPaint.roundedRect(local,
            cornerSizes(in: local), shape: CornerShape(style["corner_shape"]))) : nil
        gradient.apply(g, bounds: local, box: gradientBox, dark: drawsDark, limit: style["dynamic_range_limit"]?.string)
    }

    /// Repeating linear gradients as patterns Core Animation tiles
    /// (`GradientPatternLayer`, #661), where the gradient layer goes and
    /// clipped as it is: a live resize draws nothing new. When `draw(_:)`
    /// paints the box, it paints them instead.
    private func applyGradientPattern(_ p: BoxPlan) {
        let layers = GradientLink.layers(style["background_image"], tint: gradientTint)
        guard materialContent == nil, let layer, layerBoxEligible, !(hasBoxPaint && p.drawn), surface == nil, !cssVisibilityHidden, gradientPatterned(layers) else {
            boxPattern?.removeFromSuperlayer(); boxPattern = nil; return
        }
        guard let g = boxPattern ?? GradientLink.makePattern?() else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        boxPattern = g
        let host = pictureHost ?? layer
        if g.superlayer !== host { insertBoxSublayer(g) }
        let radius = p.radius
        let round = radius > 0 && p.oneRadius && !p.partialCorners
        if g.cornerRadius != (round ? radius : 0) { g.cornerRadius = round ? radius : 0 }
        if round, g.maskedCorners != p.corners { g.maskedCorners = p.corners }
        if g.cornerCurve != p.curve { g.cornerCurve = p.curve }
        // Each gradient's layer is turned and overhangs the box.
        if !g.masksToBounds { g.masksToBounds = true }
        let box = host === layer ? ownBox : host.bounds
        let local = CGRect(origin: .zero, size: box.size)
        g.mask = p.partialCorners ? ClipPath.mask(BorderPaint.roundedRect(local,
            cornerSizes(in: local), shape: CornerShape(style["corner_shape"]))) : nil
        g.show(layers, bounds: box, box: gradientBox, dark: drawsDark, scale: pixelScale ?? layer.contentsScale)
    }

    /// The viewport in this view's coordinates: a `background-attachment:
    /// fixed` gradient's box (LLP 1066 D7). Placed when the box paints;
    /// re-aiming it as an inner scroller moves, as iOS does, is owed here.
    var fixedGradientPort: CGRect? {
        guard let presenter, window != nil else { return nil }
        let clip = presenter.viewport.contentView
        return clip.convert(clip.bounds, to: self)
    }

    /// Where an image's pixels go on a sublayer: the visible part of the
    /// fitted image (`contentsRect` selecting it), which can carry the radius
    /// only when it is the whole content box and that is the border box, or
    /// when no corner is rounded. `nil`: `draw(_:)` paints them.
    private var imagePlan: (shown: CGRect, unit: CGRect, radius: CGFloat, corners: CACornerMask)? {
        guard kind == "image", !hasSymbolLeaf, style["image_rendering"]?.string != "pixelated", style["tint_color"] == nil, let bitmap = raster?.image else { return nil }
        let content = drawnContentBox()
        let rect = RasterGeometry.rect(natural: bitmap.naturalSize, content: content, fit: style["object_fit"]?.string ?? "fill", position: style["object_position"]?.array)
        guard let crop = RasterGeometry.crop(rect, to: content, flipped: layer?.contentsAreFlipped() ?? true) else { return nil }
        let box = ownBox
        let radii = cornerRadii(in: box)
        let radius = radii.max() ?? 0
        let oneRadius = cornerSizes(in: box).allSatisfy { abs($0.width - $0.height) < 0.01 } && radii.allSatisfy { $0 == 0 || abs($0 - radius) < 0.01 }
            && radius <= min(box.width, box.height) / 2 + 0.01
        // A shape the layer's radius cannot say draws (LLP 1077 D1).
        let shape = CornerShape(style["corner_shape"])
        // The picture fills the content box to within a hundredth of a point:
        // `object-fit: cover` scales the axis it fits to the box's length
        // through a division, which can leave it 1e-14 short (a 225×360
        // cover in a 119×179 box was 118.99999999999999 wide at x 7e-15),
        // and an exact comparison sent every cover narrower than its box to
        // `draw(_:)`, resampled on the CPU each time it came into view.
        let filled = abs(crop.shown.minX - content.minX) < 0.01 && abs(crop.shown.minY - content.minY) < 0.01
            && abs(crop.shown.maxX - content.maxX) < 0.01 && abs(crop.shown.maxY - content.maxY) < 0.01
        let fits = radius == 0 || (oneRadius && content == box && filled && (shape == nil || shape?.isAppleContinuous == true))
        return fits ? (filled ? content : crop.shown, crop.unit, radius, cornerMask(radii)) : nil
    }

    /// An image whose pixels normally come from a sublayer.
    var capturesPixels: Bool { kind == "image" && !hasSymbolLeaf && raster?.image != nil && imageLayer != nil }

    /// The image's pixels onto a sublayer, or none (`draw(_:)` paints them).
    package func applyImageLayer() {
        if ImageLink.pixelated?.apply(self) == true { return }
        if ImageLink.pixelated?.owns(imageLayer) == true { imageLayer?.removeFromSuperlayer(); imageLayer = nil }
        if cssVisibilityHidden || style["image_rendering"]?.string == "pixelated" { imageLayer?.removeFromSuperlayer(); imageLayer = nil; return }
        if let look = flightLook, let layer, kind == "image", !hasSymbolLeaf, style["tint_color"] == nil, let bitmap = raster?.image ?? look.stand?.image {
            guard let crop = RasterGeometry.crop(look.image, to: look.contentClip ?? bounds, flipped: layer.contentsAreFlipped()) else {
                imageLayer?.removeFromSuperlayer(); imageLayer = nil; return
            }
            CATransaction.begin(); CATransaction.setDisableActions(true)
            defer { CATransaction.commit() }
            let l = imageLayer ?? CALayer()
            imageLayer = l
            if l.superlayer !== (pictureHost ?? layer) { insertBoxSublayer(l) }
            l.frame = crop.shown
            l.contentsRect = crop.unit
            l.contentsGravity = .resize
            let frame = ImageLink.animated?.frame(for: self) ?? bitmap.image
            if (l.contents as AnyObject?) !== frame { l.contents = frame }
            RasterGeometry.filter(l, rendering: style["image_rendering"]?.string)
            l.cornerRadius = 0
            l.masksToBounds = false
            l.applyDynamicRange(hdr: bitmap.isHDR, headroom: bitmap.headroom, limit: style["dynamic_range_limit"]?.string)
            return
        }
        guard let layer, layerBoxEligible, let plan = imagePlan, let bitmap = raster?.image else {
            imageLayer?.removeFromSuperlayer(); imageLayer = nil; return
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        let l = imageLayer ?? CALayer()
        imageLayer = l
        // Where `draw(_:)` paints it: over the box, under the border and the children, in an extended box's extension
        if l.superlayer !== (pictureHost ?? layer) { insertBoxSublayer(l) }
        if l.frame != plan.shown { l.frame = plan.shown }
        if l.contentsRect != plan.unit { l.contentsRect = plan.unit }
        if l.contentsGravity != .resize { l.contentsGravity = .resize }
        let frame = ImageLink.animated?.frame(for: self) ?? bitmap.image
        if (l.contents as AnyObject?) !== frame { l.contents = frame }
        RasterGeometry.filter(l, rendering: style["image_rendering"]?.string)
        l.applyDynamicRange(hdr: bitmap.isHDR, headroom: bitmap.headroom, limit: style["dynamic_range_limit"]?.string)
        if l.cornerRadius != plan.radius { l.cornerRadius = plan.radius }
        let curve: CALayerCornerCurve = CornerShape(style["corner_shape"])?.isAppleContinuous == true ? .continuous : .circular
        if l.cornerCurve != curve { l.cornerCurve = curve }
        if plan.radius > 0, l.maskedCorners != plan.corners { l.maskedCorners = plan.corners }
        let clips = plan.radius > 0
        if l.masksToBounds != clips { l.masksToBounds = clips }
    }

    /// The box's sublayers keep CSS's paint order, all under the children:
    /// shadow, fill, gradient, pattern, inset shadow, image, border, column rules.
    package func insertBoxSublayer(_ l: CALayer) {
        guard let own = layer, let host = pictureLayers.contains(where: { $0 === l }) ? pictureHost : own else { return }
        let order: [CALayer?] = [shadowCaster, boxFill, boxGradient, boxPattern, insetCaster, imageLayer, boxBorder, columnRulesLayer]
        guard let rank = order.firstIndex(where: { $0 === l }) else { return }
        let z: CGFloat = host === own ? boxDecorationDepth : 0
        if l.zPosition != z { l.zPosition = z }
        if let below = order[..<rank].reversed().compactMap({ $0 }).first(where: { $0.superlayer === host }) {
            host.insertSublayer(l, above: below)
        } else {
            host.insertSublayer(l, at: 0)
        }
    }

    /// A border width as Chrome paints it: whole device pixels, and never
    /// less than one (a 0.5 pt hairline is one pixel at 1x, as `draw(_:)`'s
    /// backing store showed it).
    func devicePixels(_ width: CGFloat) -> CGFloat {
        guard width > 0 else { return 0 }
        let scale = pixelScale ?? layer?.contentsScale ?? 2
        return max(1, (width * scale + 0.001).rounded(.down)) / scale
    }

    /// The highest of the box's sublayers, which replaced content (a Canvas
    /// 2D bitmap) goes over.
    package var boxSublayersTop: CALayer? {
        [columnRulesLayer, boxBorder, imageLayer, insetCaster, boxPattern, boxGradient, boxFill, shadowCaster].compactMap { $0 }.first { $0.superlayer === layer }
    }

    /// Everything the layer can say, before `draw(_:)` or instead of it.
    func applyLayerPaint() {
        guard layerBoxEligible else { applyClipOnly(); return }
        let p = boxPlan
        applyBoxLayer(p)
        applyGradientLayer(p)
        applyImageLayer()
        applyBoxMask()
        // What the plan just decided is what `wantsUpdateLayer` answers
        // until something it reads changes.
        layerPaintCache = (hasBoxPaint && p.drawn) || (kind == "image" && !hasSymbolLeaf && raster != nil && imageLayer == nil)
    }
}

extension NodeView: BoxDecorationHost {
    func syncBoxDecorationDepth(_ z: CGFloat) {
        guard let own = layer else { return }
        let layers: [CALayer?] = [shadowCaster, boxFill, boxGradient, boxPattern, insetCaster, imageLayer, boxBorder, columnRulesLayer]
        for l in layers.compactMap({ $0 }) where l.superlayer === own {
            if l.zPosition != z { l.zPosition = z }
        }
    }
}

extension NodeView {
    /// The implicit form ground uses AppKit's desktop tint in both panes, and in a full-screen route's cover
    /// while the cover's ground shows under it.
    var standsOnSplitGround: Bool {
        guard !wrote("background_color"), case .object(let role)? = style["background_color"],
              role["sys"]?.string == "windowBackgroundColor", let presenter else { return false }
        let split = presenter.navigation.stackSplit
        if let ground = split.coverGround(under: self) { return ground }
        guard split.active || split.hasInspector else { return false }
        return isDescendant(of: presenter.viewport) || split.pane(holding: self) != nil
    }
}
#endif
