// A scaled iframe on macOS. AppKit's geometry knows nothing of a layer's
// transform: the host carries its own hit test through a transformed box's
// plane (`SpaceTransform.swift`), but a web view converts each event's
// window point itself, by AppKit's geometry. Under a layer that scales it,
// the page would hear every press, hover and wheel where the unscaled box
// would be, where Chromium delivers them where the frame is drawn. So an
// iframe's 2D upright affine transform (scale, rotation, reflection, and
// translation when a list is present) goes into view geometry instead: its web
// view lies in a holder whose bounds are the box and whose frame/rotation/unit
// scale follow the transform about `transform-origin`, so AppKit maps drawing
// and events alike. The holder paints the iframe's own background, border,
// material and inset shadow alongside the page and carries its overflow clip
// and authored mask. `backdrop-filter` lives on a sibling `BackdropStand` in
// the node's superlayer so it blurs behind the iframe. Outer shadows stay on
// the node's layer outside the overflow clip, moving through the same geometry,
// except while `BoxFilter` is active: then outer shadows move onto the holder
// (with overflow clipped on an inner `FrameClipView`) so the filter and its
// authored clip apply to both together.
#if os(macOS)
import AppKit

/// Inner overflow-clipping layer inside `FrameScaleHolder`, used while a
/// `BoxFilter` renders an outer `box-shadow` on the holder's own unclipped layer.
final class FrameClipView: NSView {
    weak var owner: NodeView?
    override var isFlipped: Bool { true }
    override var wantsUpdateLayer: Bool {
        guard let node = owner else { return true }
        return ((!node.hasBoxPaint || node.materialContent != nil)
                && !(Capture.capturing && Capture.web[ObjectIdentifier(node)] != nil))
            || node.cssVisibilityHidden
    }
    override func updateLayer() { layer?.contents = nil }
    override func draw(_ rect: NSRect) {
        guard let node = owner else { return }
        node.drawFrameBox()
        if !node.cssVisibilityHidden, Capture.capturing, let picture = Capture.web[ObjectIdentifier(node)] {
            picture.draw(in: bounds, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        }
    }
}

/// The web view's holder in a scaled or transformed iframe's node.
final class FrameScaleHolder: NSView {
    enum MirrorAxis { case none, x, y }
    weak var owner: NodeView?
    /// Which local axis has `scaleUnitSquare` inverted for a reflection.
    var mirrorAxis: MirrorAxis = .none
    var mirrored: Bool { mirrorAxis != .none }
    /// Optional inner overflow clip used when `BoxFilter` includes outer shadows on `self.layer`.
    var clipView: FrameClipView?
    /// The view holding `web`, `materialView` and `insetCaster`.
    var contentHost: NSView { clipView ?? self }

    override var isFlipped: Bool { true }
    override var wantsUpdateLayer: Bool {
        guard clipView == nil, let node = owner else { return true }
        return ((!node.hasBoxPaint || node.materialContent != nil)
                && !(Capture.capturing && Capture.web[ObjectIdentifier(node)] != nil))
            || node.cssVisibilityHidden
    }
    override func updateLayer() { layer?.contents = nil }
    override func draw(_ rect: NSRect) {
        guard clipView == nil, let node = owner else { return }
        node.drawFrameBox()
        if !node.cssVisibilityHidden, Capture.capturing, let picture = Capture.web[ObjectIdentifier(node)] {
            picture.draw(in: bounds, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        }
    }

    func markContentNeedsDisplay() { (clipView ?? self).needsDisplay = true }
}

extension NodeView {
    /// The `FrameScaleHolder` currently holding `web`, when one has been created.
    var frameHolder: FrameScaleHolder? {
        (web?.superview as? FrameScaleHolder) ?? (web?.superview?.superview as? FrameScaleHolder)
    }

    /// The view inside `frameHolder` that hosts `web` and any native material.
    var frameContentHost: NSView? { frameHolder?.contentHost }

    /// The iframe's own background, captured inset shadow and border, drawn in
    /// `FrameScaleHolder` so the holder's transform, clip and mask apply to them
    /// alongside the guest page without clipping the moved holder on the node.
    func drawFrameBox() {
        guard hasBoxPaint, !cssVisibilityHidden, materialContent == nil else { return }
        let box = ownBox
        let rounded = cornerRadii(in: box).contains { $0 > 0 }
        lazy var path = roundedPath(in: box)
        drawBackground(path, rounded: rounded)
        if let ctx = NSGraphicsContext.current?.cgContext { drawCapturedInsetShadow(ctx) }
        drawBoxBorder()
    }

    /// The node's `scale` and upright `transform` list (and `translate` and
    /// `rotate` when a list is present) composed about `transform-origin` when
    /// view geometry can carry them (non-singular upright affine, including
    /// reflections, with no 3D or flight), else nil so the layer takes them in
    /// CSS order. A box with a list plays its motion by the engine's samples,
    /// never on the layer, so geometry can carry all of it; a lifted Arrange
    /// row is moved by its frame.
    var frameGeometryTransform: CGAffineTransform? {
        guard web != nil, flightLook == nil, !standsInSpace else { return nil }
        guard listMatrix != nil || (rotate == 0 && scale.x != 0 && scale.y != 0) else { return nil }
        var core = CGAffineTransform(rotationAngle: rotate * .pi / 180).scaledBy(x: scale.x, y: scale.y)
        if let m = listMatrix { core = Self.upright(m).concatenating(core) }
        // View geometry (`frame` + `frameRotation` + `bounds` + X reflection)
        // carries rotation and reflection after axis-aligned scale: the shear a
        // turn under an unequal scale makes is dropped from the linear part,
        // before `transform-origin` applies, so the origin stays where it is drawn.
        if abs(core.a * core.c + core.b * core.d) > 1e-6 * hypot(core.a, core.b) * hypot(core.c, core.d) {
            core = Self.upright(core)
        }
        let det = core.a * core.d - core.b * core.c
        guard det != 0, det.isFinite else { return nil }
        let o = transformOriginPoint
        let shift = listMatrix == nil || presenter?.reorders.lifts(id) == true ? .zero : translate
        return CGAffineTransform(translationX: -o.x, y: -o.y).concatenating(core)
            .concatenating(CGAffineTransform(translationX: o.x + shift.x, y: o.y + shift.y))
    }

    /// LLP 1123 D15: tell an iframe's guest how much of its web view lies in the unsafe area of its owner's view,
    /// `owner`, as AppKit gives that view (`ScrollInsetsMac.band`), so WebKit keeps the page's fixed and sticky content
    /// clear of the title bar, toolbar and band its reach draws it under, and the range that has moved through in the
    /// owner's `configuration` (`OwnerUpdateMac.configuration`), which WebKit's small and large viewports take. Out of a
    /// window, or out of `owner`, nothing is written. Called as its reach and the band move.
    package func writeObscured(in owner: NSView, configuration: UInt64?) {
        guard let web, web.window != nil, web.isDescendant(of: owner), let presenter else { return }
        let b = ScrollInsetsMac.band(of: web, in: owner)
        presenter.session?.webviews.obscure(self, top: b[0], left: b[3], bottom: b[2], right: b[1], configuration: configuration)
    }

    /// Syncs an iframe's obscured insets against its enclosing owner view (LLP 1123 D15).
    package func syncWebObscured() {
        guard web != nil, let owner = presenter?.ownerTerms.ownerView(of: self) else { return }
        writeObscured(in: owner, configuration: owner.window.map { OwnerUpdateMac.configuration(of: $0) })
    }

    /// Moves `materialView` (or `glassIsolation`, plus any parked `materialContent`)
    /// into `host`, positioned below `web` when present, and sizes it to `host`.
    func syncFrameMaterial(into host: NSView) {
        guard let material = glassIsolation ?? materialView else { return }
        let parked = materialContent.flatMap {
            $0.superview === material.superview && !$0.isDescendant(of: material) ? $0 : nil
        }
        let below = web?.superview === host ? web : host.subviews.first
        GlassGroups.moving(in: self) {
            if material.superview !== host {
                host.addSubview(material, positioned: .below, relativeTo: below)
            }
            if let parked, parked.superview !== host {
                host.addSubview(parked, positioned: .above, relativeTo: material)
            }
        }
        sizeMaterial()
    }

    /// Keeps overflow clipping on an inner `FrameClipView` when `BoxFilter`
    /// renders outer shadows on `frameHolder.layer`, so the shadow is filtered
    /// with the iframe without being clipped by its overflow edge.
    func syncFrameClip() {
        guard let holder = frameHolder, let web else { return }
        let want = hasBoxFilter && overflowClips && shadowColor != nil
        if want, holder.clipView == nil {
            let clip = FrameClipView(frame: holder.bounds)
            clip.owner = self
            clip.wantsLayer = true
            clip.autoresizingMask = [.width, .height]
            holder.addSubview(clip)
            clip.addSubview(web)
            web.frame = clip.bounds
            holder.clipView = clip
            syncFrameMaterial(into: clip)
            if let inset = insetCaster, let cl = clip.layer, inset.superlayer !== cl {
                cl.insertSublayer(inset, at: 0)
            }
            holder.layer?.masksToBounds = false
            holder.layer?.cornerRadius = 0
            holder.layer?.cornerCurve = .circular
            holder.needsDisplay = true
            clip.needsDisplay = true
        } else if !want, let clip = holder.clipView {
            holder.clipView = nil
            holder.addSubview(web)
            web.frame = holder.bounds
            syncFrameMaterial(into: holder)
            if let inset = insetCaster, let hl = holder.layer, inset.superlayer !== hl {
                hl.insertSublayer(inset, at: 0)
            }
            clip.removeFromSuperview()
            holder.needsDisplay = true
        }
    }

    /// The web view placed in the box: in a holder once the frame has been
    /// scaled, reflected or shifted by a `transform` list (kept at identity
    /// after, so the page is not moved between views again), else filling the box.
    func placeWeb() {
        defer { alignShadowCasters() }
        // A holder that no longer holds the web view (one a new partition's
        // replaced, `WebModule.replaceView`) goes, so it neither paints the
        // box a second time nor takes hits where it was.
        let held = frameHolder
        var released = false
        for case let stale as FrameScaleHolder in subviews where stale !== held {
            if let mat = glassIsolation ?? materialView, mat.isDescendant(of: stale) {
                syncFrameMaterial(into: self)
            }
            stale.removeFromSuperview()
            released = true
        }
        // The box's own paint, clip, mask, backdrop, filter and inset shadow return to the node.
        func restore() {
            syncShadowClip()
            applyBoxLayer()
            applyBackdrop()
            applyShadow()
            if hasBoxFilter { renderFilter() }
            needsDisplay = true
        }
        guard let web else {
            if released { restore() }
            return
        }
        let box = ownBox
        let geometry = frameGeometryTransform
        var holder = held
        var adopted = false
        if holder == nil, let geometry, !geometry.isIdentity {
            let made = FrameScaleHolder(frame: box)
            made.owner = self
            made.wantsLayer = true
            addSubview(made, positioned: .below, relativeTo: web.superview === self ? web : clipBox)
            made.addSubview(web)
            holder = made
            adopted = true
            syncFrameMaterial(into: made)
            syncFrameClip()
        }
        guard let holder else {
            web.frame = box
            if released { restore() }
            syncWebObscured()
            return
        }
        let g = geometry ?? .identity
        let mirror: FrameScaleHolder.MirrorAxis = if g.a * g.d - g.b * g.c < 0, box.width > 0, box.height > 0 {
            g.a > 0 ? .y : .x
        } else {
            .none
        }
        let origin = switch mirror {
        case .none: box.origin.applying(g)
        case .x: NSPoint(x: box.maxX, y: box.minY).applying(g)
        case .y: NSPoint(x: box.minX, y: box.maxY).applying(g)
        }
        let sx = hypot(g.a, g.b), sy = hypot(g.c, g.d)
        let angle = (mirror == .x ? atan2(-g.b, -g.a) : atan2(g.b, g.a)) * 180 / .pi
        let resized = holder.bounds.size != box.size
        let nextFrame = NSRect(origin: origin, size: CGSize(width: box.width * sx, height: box.height * sy))
        let frameResized = holder.frame.size != nextFrame.size
        let moved = adopted || holder.frame != nextFrame || abs(holder.frameRotation - angle) > 1e-6 || holder.mirrorAxis != mirror || resized
        if moved {
            switch holder.mirrorAxis {
            case .none: break
            case .x: holder.scaleUnitSquare(to: NSSize(width: -1, height: 1))
            case .y: holder.scaleUnitSquare(to: NSSize(width: 1, height: -1))
            }
            holder.mirrorAxis = .none
            if holder.frameRotation != 0 { holder.frameRotation = 0 }
            holder.frame = nextFrame
            if angle != 0 { holder.frameRotation = angle }
            holder.bounds = NSRect(origin: .zero, size: box.size)
            switch mirror {
            case .none: break
            case .x:
                holder.scaleUnitSquare(to: NSSize(width: -1, height: 1))
                holder.translateOrigin(to: NSPoint(x: -box.width, y: 0))
            case .y:
                holder.scaleUnitSquare(to: NSSize(width: 1, height: -1))
                holder.translateOrigin(to: NSPoint(x: 0, y: -box.height))
            }
            holder.mirrorAxis = mirror
        }
        if let clip = holder.clipView, clip.frame != holder.bounds { clip.frame = holder.bounds }
        let host = holder.contentHost
        if web.frame != host.bounds { web.frame = host.bounds }
        if materialView != nil { syncFrameMaterial(into: host) }
        if adopted {
            if let f = boxFilter, layer?.mask === f.hide { layer?.mask = nil }
            syncShadowClip()
            applyShadow()
            needsDisplay = true
        }
        if adopted || resized { applyBoxLayer() }
        if (!backdropOperations.isEmpty || backdropStand != nil) && (adopted || moved) { applyBackdrop() }
        if hasBoxFilter && (adopted || moved) { renderFilter(fresh: adopted || resized) }
        if adopted || resized || frameResized { holder.markContentNeedsDisplay() }
        syncWebObscured()
    }

    /// The outer shadow casts from the node's layer when unfiltered, outside
    /// the holder's clip, so it follows the holder's geometry there. When
    /// `BoxFilter` is active, the caster lives on the holder's layer in local
    /// coordinates so the filter and its authored clip apply to both together.
    func alignShadowCasters() {
        guard let caster = shadowCaster else { return }
        let onHolder = frameHolder != nil && caster.superlayer === frameHolder?.layer
        let g = frameHolder == nil || onHolder ? .identity : frameGeometryTransform ?? .identity
        caster.place(through: g)
        applyBoxMask()
    }
}
#endif
