// CSS `backdrop-filter` on both Apple platforms (LLP 1053.000 D2).
//
// macOS: Core Image's Gaussian as the node layer's public
// `backgroundFilters`, run between the sRGB tone curves because Core Image
// blurs linear light and Chrome blurs encoded values; measured against
// Chrome's picture of scripts/fixtures/backdrop.contract its σ lands within
// 0.05 pt. Core Animation hands the filters the backdrop past the box,
// where Chrome reads only the box and mirrors it past its edges; the chain
// mirrors the box first, so the edges land within 2/255 per channel of
// Chrome's (#129's panels; a turned or skewed box still reads past it).
// AppKit filters a layer's backdrop only when the layer masks to its
// bounds, and the backdrop it sees is the superlayer's subtree: the
// parent's paint and the earlier siblings, not what a further ancestor
// paints. Both are declared (LLP 1053.000 §3, LLP 1001 §1): a backdrop
// node clips its children to its border box, and paint above its parent
// shows through unblurred. The node's own background and border draw over
// the blur, as CSS orders them; its outer shadows cast from a layer beside
// its own, which the mask would clip (`Mac/BackdropShadowMac.swift`).
//
// iOS has no public arbitrary-radius backdrop blur (`backgroundFilters` is
// macOS-only and `CABackdropLayer` is private), so a blur maps to the
// blur style nearest it by measured pixels (`.light`, Charlie 2026-09-27),
// or `.dark` in the dark appearance, drawn as the node's material view
// under its children: a declared deviation with its measured bound
// (LLP 1053.000 §3). `backgroundMaterial` stays the host-policy
// spelling and wins on a node that has both, on every host.
import CExact
import CoreGraphics
#if os(iOS) || os(tvOS)
import UIKit
#else
import AppKit
#endif

/// `backgroundMaterial`'s vocabulary (LLP 1053.000 D4): the schema's table,
/// read through `exact_material_platform`, as this platform's own names.
package enum Materials {
    #if os(iOS) || os(tvOS)
    static let platformCode: UInt8 = 0
    #else
    static let platformCode: UInt8 = 1
    #endif

    /// Whether `name` is a glass effect (`UIGlassEffect`, `NSGlassEffectView`).
    package static func glass(_ name: String?) -> Bool { name == "glass" || name == "glass-clear" }

    /// The schema's name on this platform for `name`, and whether that is a
    /// stand-in for a material this platform lacks; nil for no such name.
    static func platform(_ name: String) -> (apple: String, standIn: Bool)? {
        var bytes = Array(name.utf8)
        var out: UnsafePointer<UInt8>?
        let n = exact_material_platform(&bytes, bytes.count, platformCode, &out)
        guard n > 0, let out else { return nil }
        let value = String(decoding: UnsafeBufferPointer(start: out, count: n), as: UTF8.self)
        return value.hasPrefix("~") ? (String(value.dropFirst()), true) : (value, false)
    }

    private static var noted = Set<String>()

    /// This platform's name for `name`: a stand-in where the table names
    /// one, silently (Charlie, 2026-09-27: "ok, (b)"; the agent's `state`
    /// shows it, `agentMaterial`); an unknown name draws `ultra-thin`'s and
    /// is logged once (`log`).
    static func resolve(_ name: String, log: (String) -> Void) -> String {
        if let (apple, _) = platform(name) { return apple }
        if noted.insert(name).inserted { log("backgroundMaterial `\(name)` is not a material; drawing ultra-thin") }
        return platform("ultra-thin")!.apple
    }

    /// What the agent's `state` reports for material `name`: the platform's
    /// material, a stand-in marked as one, or the fallback for an unknown name.
    static func agentMaterial(_ name: String) -> [String: Any] {
        guard let (apple, standIn) = platform(name) else {
            return ["name": name, "drawn": platform("ultra-thin")!.apple, "unknown": true]
        }
        return ["name": name, "drawn": apple, "standIn": standIn]
    }

    #if os(iOS) || os(tvOS)
    /// A `UIBlurEffect.Style` by its Swift name.
    static func blurStyle(_ apple: String) -> UIBlurEffect.Style? {
        switch apple {
        case "extraLight": .extraLight
        case "light": .light
        case "dark": .dark
        case "regular": .regular
        case "prominent": .prominent
        #if !os(tvOS)
        case "systemUltraThinMaterial": .systemUltraThinMaterial
        case "systemThinMaterial": .systemThinMaterial
        case "systemMaterial": .systemMaterial
        case "systemThickMaterial": .systemThickMaterial
        case "systemChromeMaterial": .systemChromeMaterial
        case "systemUltraThinMaterialLight": .systemUltraThinMaterialLight
        case "systemThinMaterialLight": .systemThinMaterialLight
        case "systemMaterialLight": .systemMaterialLight
        case "systemThickMaterialLight": .systemThickMaterialLight
        case "systemChromeMaterialLight": .systemChromeMaterialLight
        case "systemUltraThinMaterialDark": .systemUltraThinMaterialDark
        case "systemThinMaterialDark": .systemThinMaterialDark
        case "systemMaterialDark": .systemMaterialDark
        case "systemThickMaterialDark": .systemThickMaterialDark
        case "systemChromeMaterialDark": .systemChromeMaterialDark
        #endif
        default: nil
        }
    }
    #else
    /// An `NSVisualEffectView.Material` by its Swift name.
    static func material(_ apple: String) -> NSVisualEffectView.Material? {
        switch apple {
        case "titlebar": .titlebar
        case "selection": .selection
        case "menu": .menu
        case "popover": .popover
        case "sidebar": .sidebar
        case "headerView": .headerView
        case "sheet": .sheet
        case "windowBackground": .windowBackground
        case "hudWindow": .hudWindow
        case "fullScreenUI": .fullScreenUI
        case "toolTip": .toolTip
        case "contentBackground": .contentBackground
        case "underWindowBackground": .underWindowBackground
        case "underPageBackground": .underPageBackground
        default: nil
        }
    }
    #endif
}

/// The kernel's ordered backdrop operations, decoded once from its typed wire.
enum BackdropOperation: Equatable {
    case blur(CGFloat), saturate(CGFloat)

    init?(_ value: BatchValue) {
        guard case .object(let fields) = value else { return nil }
        if let n = fields["blur"]?.number { self = .blur(CGFloat(n)) }
        else if let n = fields["saturate"]?.number { self = .saturate(CGFloat(n)) }
        else { return nil }
    }
}

extension NodeView {
    /// Its `-exact-glass-tint` in its colour scheme, nil where unset: the
    /// tint of its glass material (`UIGlassEffect`, `NSGlassEffectView`).
    package var glassTint: CGColor? { cgColor("glass_tint") }

    var backdropOperations: [BackdropOperation] {
        style["backdrop_filter"]?.array?.compactMap(BackdropOperation.init) ?? []
    }

    /// A dialog's `::backdrop` `backdrop-filter` (LLP 1035.001 D11).
    var backdropPartOperations: [BackdropOperation] {
        style["backdrop_part_filter"]?.array?.compactMap(BackdropOperation.init) ?? []
    }

    /// The material this node asks for: the host-policy prop, else a
    /// backdrop, else a popover's default surface (UIKit's popover glass).
    var materialRequest: String? {
        if let material = props["backgroundMaterial"] { return material }
        if !backdropOperations.isEmpty { return "backdrop" }
        // An authored corner the glass can't take (not one circle): no default surface, rather than a square one.
        return defaultSurfaceRadius == nil || unevenCorners ? nil : "glass"
    }

    /// The corner of a popover's default surface (LLP 1021; theme2
    /// 2026-10-21 19:55): the compiler marks a popover whose author wrote no
    /// surface (`defaultSurface`), and the host sends the corner only where
    /// this platform's metrics give one (`popover-radius`: iOS's, measured
    /// against iOS 26's glass popover on iOS 27; an earlier iOS draws the
    /// glass's ultra-thin stand-in with that corner and shadow, unmeasured
    /// against the pre-glass popover, no older runtime being installed). It
    /// is a popover while `popover` says so; a menu, by its role or as a
    /// node's context menu, is the platform's own, which the Mac draws
    /// under one it paints (`paintedMenuRadius`). Nil: none here.
    var defaultSurfaceRadius: CGFloat? {
        #if os(macOS)
        if let radius = paintedMenuRadius { return radius }
        #endif
        guard props["defaultSurface"] == "true", props["popover"] != nil, props["accessibilityRole"] != "menu",
              let radius = props["defaultSurfaceRadius"].flatMap(Double.init) else { return nil }
        #if os(iOS)
        if let id = props["id"], let presenter,
           presenter.carrying("contextPopover").contains(where: { $0.props["contextPopover"] == id })
            || presenter.textViews.values.contains(where: { $0.hasInlineContextPopover && $0.inlineText.contains { $0.props["contextPopover"] == id } }) { return nil }
        #endif
        return CGFloat(radius)
    }

    /// The corners actually painted, including the platform's unsaid popover surface.
    func effectiveCornerSizes(in rect: CGRect) -> [CGSize] {
        if materialView != nil, !writesCorner, let radius = defaultSurfaceRadius {
            return BorderPaint.reduced(Array(repeating: CGSize(width: radius, height: radius), count: 4), in: rect)
        }
        return cornerSizes(in: rect)
    }

    #if os(iOS) || os(tvOS)
    /// A scroller's children are its scroll view's, which clips them to its own square bounds, so the scroll view
    /// takes the corner that clips them ([CSS Backgrounds 3 §5.3](https://drafts.csswg.org/css-backgrounds-3/#corner-clipping)):
    /// a default surface's while that applies, as its glass has it, else its author's one radius over the corners
    /// that have one. The author's is left off where the node's own layer clips the scroll view (`clipsItself`) and
    /// where the scroll view is drawn past the box (`scrollOutset`).
    ///
    /// CSS clips at the padding edge, whose corners are the box's less the borders beside them. With no border and
    /// one circular or Apple-continuous radius over any subset of corners, that edge is the scroll view's bounds and
    /// its layer's radius says it. With a border the scroll view sits at the padding box (`syncScrollPort`), where its
    /// bounds are a square edge and its layer's radius one circle over the corners that have it. Any other edge
    /// (corners that differ, elliptical ones, another `corner-shape`), or a scroll view still at the border box, masks
    /// the layer with the padding edge (`ScrollView.clip(toPaddingEdge:inset:)`), so a translucent border shows the
    /// box's ground and not the children; at the border box its scroll indicators keep inside the border.
    package func syncScrollCorner(settling: Bool = false) {
        guard let scroll else { return }
        syncScrollPort(scroll, settling: settling)
        let each: [CACornerMask] = [.layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner]
        var radius: CGFloat = 0, corners = CACornerMask(each), curve = CALayerCornerCurve.circular, edge: CGPath?, border = UIEdgeInsets.zero
        let box = laidOutBox
        /// One circle within Core Animation's own limit, half the shorter side, as `applyBoxLayer` asks of the box's.
        func oneCircle(_ sizes: [CGSize], in rect: CGRect) -> CGFloat? {
            let widest = sizes.map(\.width).max() ?? 0
            let one = widest <= min(rect.width, rect.height) / 2 + 0.01
                && sizes.allSatisfy { abs($0.width - $0.height) < 0.01 && ($0.width == 0 || abs($0.width - widest) < 0.01) }
            return one ? widest : nil
        }
        if materialView != nil, defaultSurfaceRadius != nil {
            // The corner the glass has: the author's (one circle) or the default's.
            radius = effectiveCornerSizes(in: box).first?.width ?? 0
            curve = .continuous
        } else if scrollOutset == .zero {
            let sizes = cornerSizes(in: box), shape = CornerShape(style["corner_shape"])
            let widths = scrollBorderWidths
            let hasRadius = sizes.contains { $0.width > 0 && $0.height > 0 }
            if widths != .zero {
                let inner = CGRect(x: box.minX + widths.left, y: box.minY + widths.top, width: max(0, box.width - widths.left - widths.right),
                                   height: max(0, box.height - widths.top - widths.bottom))
                let radii = BorderPaint.contentRadii(sizes, outer: box, inner: inner)
                let atPaddingBox = scroll.portInset != .zero
                if atPaddingBox, radii.allSatisfy({ $0.width <= 0 || $0.height <= 0 }) {
                    // The bounds clip the square padding edge.
                } else if atPaddingBox, shape == nil, let circle = oneCircle(radii, in: inner) {
                    radius = circle
                    corners = CACornerMask(zip(radii, each).filter { $0.0.width > 0 }.map(\.1))
                } else {
                    edge = BorderPaint.roundedRect(inner, radii, shape: shape)
                    if !atPaddingBox { border = widths }
                }
            } else if !clipsItself, hasRadius {
                if (shape?.isAppleContinuous ?? true), let circle = oneCircle(sizes, in: box) {
                    radius = circle
                    corners = CACornerMask(zip(sizes, each).filter { $0.0.width > 0 }.map(\.1))
                    if shape != nil { curve = .continuous }
                } else {
                    edge = BorderPaint.roundedRect(box, sizes, shape: shape)
                }
            }
        }
        let layer = scroll.layer
        if layer.cornerRadius != radius { layer.cornerRadius = radius }
        if layer.cornerCurve != curve { layer.cornerCurve = curve }
        if radius > 0, layer.maskedCorners != corners { layer.maskedCorners = corners }
        // A layout transition's surface masks the scroll view itself until it ends (`Surface.swift`).
        if surface == nil { scroll.clip(toPaddingEdge: edge, inset: border) }
        else { scroll.paddingInset = border }
    }
    #endif

    /// Whether its author's corners cannot be taken by a default glass surface:
    /// a non-Apple `corner-shape`, corners that differ, or a non-point radius (a
    /// percentage is an ellipse on a box that isn't square; a calculation waits on
    /// its basis).
    var unevenCorners: Bool {
        if let shape = CornerShape(style["corner_shape"]), !shape.isAppleContinuous { return true }
        let corners = ["top_left", "top_right", "bottom_right", "bottom_left"].map { style["border_radius_" + $0] ?? style["border_radius"] ?? .number(0) }
        return Set(corners.map(\.key)).count > 1 || corners.contains { $0.number == nil }
    }

    /// Whether its author wrote a corner, even 0: theirs, not the default's.
    var writesCorner: Bool {
        style["border_radius"] != nil || ["top_left", "top_right", "bottom_right", "bottom_left"].contains { style["border_radius_" + $0] != nil }
    }

    /// That surface's shadow, black at the metrics' alpha, offset down and
    /// blurred as they say (`defaultSurfaceShadow`: "y blur alpha"); in the
    /// light appearance only, as UIKit's popover casts it (none in dark,
    /// measured over a coloured page).
    var defaultSurfaceShadow: BoxShadowSpec? {
        guard defaultSurfaceRadius != nil, !drawsDark, let parts = props["defaultSurfaceShadow"]?.split(separator: " ").compactMap({ Double($0) }),
              parts.count == 3 else { return nil }
        return BoxShadowSpec(color: CGColor(gray: 0, alpha: parts[2]), offset: CGSize(width: 0, height: parts[0]),
                             blur: parts[1], spread: 0, inset: false)
    }
}

#if os(iOS) || os(tvOS)
/// The system material approximation, remembering its authored functions.
final class BackdropEffectView: UIVisualEffectView {
    var operations: [BackdropOperation] = []
    /// The style it draws, its appearance's (`Backdrop.style`)
    private(set) var style: UIBlurEffect.Style = .light
    private var appearance: (any UITraitChangeRegistration)?

    /// The blur for its appearance, which it draws again while it shows one
    /// as the appearance changes, as a `::backdrop`'s does
    func blur() -> UIBlurEffect {
        style = Backdrop.style(traitCollection)
        appearance = appearance ?? registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (view: BackdropEffectView, _: UITraitCollection) in
            guard view.effect != nil, Backdrop.style(view.traitCollection) != view.style else { return }
            view.effect = view.blur()
        }
        return UIBlurEffect(style: style)
    }
}

extension NodeView {
    /// Whether the approximation is stale after a style update.
    var backdropStale: Bool {
        (materialView as? BackdropEffectView).map { $0.operations != backdropOperations } ?? false
    }

    /// Whether its glass reacts to a touch (`UIGlassEffect.isInteractive`):
    /// its `glassInteractive`, else whether it can be pressed now. `aria-disabled`
    /// leaves the press to run, so only `disabled` and `inert` stop the glass.
    package var glassInteracts: Bool {
        props["glassInteractive"].map { $0 == "true" } ?? (handlers.contains("press") && !disabled && !inert)
    }

    /// The effect for material `kind` (LLP 1053.000 D4): a glass effect on
    /// iOS 26 (else ultra-thin), otherwise the table's blur style.
    func materialEffect(_ kind: String, interactive: Bool) -> UIVisualEffect {
        let apple = Materials.resolve(kind) { [weak self] in self?.presenter?.session?.log($0) }
        if apple == "glass" || apple == "glassClear" {
            if #available(iOS 26.0, tvOS 26.0, *) {
                let glass = UIGlassEffect(style: apple == "glass" ? .regular : .clear)
                glass.isInteractive = interactive
                glass.tintColor = glassTint.map { UIColor(cgColor: $0) }
                return glass
            }
            #if os(tvOS)
            // tvOS has no system materials; .regular is its nearest blur.
            return UIBlurEffect(style: .regular)
            #else
            return UIBlurEffect(style: .systemUltraThinMaterial)
            #endif
        }
        #if os(tvOS)
        return UIBlurEffect(style: Materials.blurStyle(apple) ?? .regular)
        #else
        return UIBlurEffect(style: Materials.blurStyle(apple) ?? .systemUltraThinMaterial)
        #endif
    }

    /// Its `::backdrop`'s `backdrop-filter` (LLP 1035.001 D11): the system's
    /// blur a box's draws (`Backdrop.style`). Nil where none is written or
    /// where every function is the identity (`blur(0)`, `saturate(1)`).
    package var backdropPartBlur: UIBlurEffect.Style? {
        guard backdropPartOperations.contains(where: { $0 != .blur(0) && $0 != .saturate(1) }) else { return nil }
        return Backdrop.style(traitCollection)
    }

    /// The backdrop blur's effect, nil when this is not a backdrop.
    func backdropEffect() -> UIVisualEffect? {
        guard let view = materialView as? BackdropEffectView else { return nil }
        view.operations = backdropOperations
        return view.blur()
    }
}

enum Backdrop {
    /// The style for a blur of any σ in `traits`' appearance. The system
    /// styles blur with their own Gaussian (σ ≈ 19–33 pt on the iOS
    /// simulator, whatever σ was asked) and tint, so none is nearer another
    /// σ. Measured against Chrome over the parity page, `.light` is nearest
    /// in every case, the tinted glass included (LLP 1053.000 §3; Charlie,
    /// 2026-09-27: "yes switch to regular or light"). The dark appearance
    /// takes `.dark`, whose tint darkens what it blurs as `.light`'s
    /// lightens it.
    static func style(_ traits: UITraitCollection) -> UIBlurEffect.Style { traits.userInterfaceStyle == .dark ? .dark : .light }
}
#else
import CoreImage

extension NodeView {
    /// The layer's backdrop blur, or none; a material (`backgroundMaterial`)
    /// takes the node's backdrop instead.
    func applyBackdrop() {
        backdropCoverChanged() // a ring it covers goes (`Mac/BackdropCoverMac.swift`)
        guard let ownLayer = layer else { return }
        let holder = frameHolder
        if let hl = holder?.layer, hl.backgroundFilters != nil { hl.backgroundFilters = nil }
        let operations = !cssVisibilityHidden && materialView == nil && props["backgroundMaterial"] == nil ? backdropOperations : []
        guard !operations.isEmpty else {
            let hadStand = backdropStand != nil
            removeBackdropStand()
            if ownLayer.backgroundFilters != nil || backdropDrawn != nil || hadStand {
                ownLayer.backgroundFilters = nil
                backdropDrawn = nil
                if holder != nil { applyBoxLayer() }
                syncEllipticalClip()
                syncShadowStand()
            }
            return
        }
        if !layerUsesCoreImageFilters { layerUsesCoreImageFilters = true }
        // Core Animation hands the filters the backdrop in the superlayer's
        // space, where the box is the frame moved and scaled by the layer's
        // transform about its anchor (a press, a flight, `translate`). A
        // turned, skewed or 3D layer, or one under a parent's perspective,
        // reads past its box: not measured.
        // For a `FrameScaleHolder` iframe, `backgroundFilters` live on a
        // sibling `BackdropStand` in `ownLayer.superlayer` so they sample the
        // parent and earlier siblings behind the iframe rather than `ownLayer`.
        let l: CALayer
        let t: CATransform3D
        if holder != nil {
            if ownLayer.backgroundFilters != nil { ownLayer.backgroundFilters = nil }
            l = ensureBackdropStand()
            t = backdropStandTransform(for: ownLayer)
        } else {
            removeBackdropStand()
            l = ownLayer
            t = ownLayer.transform
        }
        let size = frame.size
        let anchor = CGPoint(x: ownLayer.anchorPoint.x * size.width, y: ownLayer.anchorPoint.y * size.height)
        let flat = ownLayer.superlayer.map { CATransform3DIsIdentity($0.sublayerTransform) } ?? true
        let box: CGRect? = flat && CATransform3DIsAffine(t) && abs(t.m12) < 1e-6 && abs(t.m21) < 1e-6
            ? CGRect(origin: CGPoint(x: -anchor.x, y: -anchor.y), size: size).applying(CATransform3DGetAffineTransform(t))
                .standardized.offsetBy(dx: frame.minX + anchor.x, dy: frame.minY + anchor.y)
            : nil
        let drawn = BackdropDrawn(operations: operations, box: box)
        if backdropDrawn != drawn || l.backgroundFilters == nil {
            l.backgroundFilters = Backdrop.filters(drawn)
            backdropDrawn = drawn
        }
        // AppKit filters the backdrop only inside a masking layer; one equal
        // circular or continuous radius rides it (unequal/elliptical/shaped
        // corners clip through `BoxMaskMac.swift`).
        if holder != nil {
            if clipsToBounds { clipsToBounds = false }
            if !l.masksToBounds { l.masksToBounds = true }
        } else if !clipsToBounds {
            clipsToBounds = true
        }
        let radii = cornerSizes(in: bounds)
        let first = radii[0]
        let circular = radii.allSatisfy { abs($0.width - $0.height) < 0.01 && abs($0.width - first.width) < 0.01 }
            && first.width <= min(bounds.width, bounds.height) / 2 + 0.01
        let shape = CornerShape(style["corner_shape"])
        let continuous = shape?.isAppleContinuous == true && circular
        let shaped = shape != nil && !continuous
        let radius = circular && !shaped ? first.width : 0
        let curve: CALayerCornerCurve = continuous ? .continuous : .circular
        if l.cornerRadius != radius { l.cornerRadius = radius }
        if l.cornerCurve != curve { l.cornerCurve = curve }
        if holder != nil { followBackdropStand() }
        syncEllipticalClip()
        // The mask would clip the outer shadows: they cast beside the layer,
        // which they follow as it moves (`BackdropShadowMac.swift`).
        syncShadowStand()
    }
}

/// What lies beneath a modal dialog on macOS, over the page or the window a
/// sheet is attached to: its `::backdrop` filter beneath its colour (LLP
/// 1035.001 D11).
class DialogDim: NSView {
    private var drawn: BackdropDrawn?

    /// `operations` over what lies beneath this view in its superview, as a
    /// box's `backdrop-filter` is drawn. It covers what it filters, so its
    /// frame is the box.
    func filterBackdrop(_ operations: [BackdropOperation]) {
        let drawn = operations.isEmpty ? nil : BackdropDrawn(operations: operations, box: frame)
        guard drawn != self.drawn else { return }
        if drawn != nil { wantsLayer = true }
        guard let layer else { return }
        self.drawn = drawn
        guard let drawn else { return layer.backgroundFilters = nil }
        if !layerUsesCoreImageFilters { layerUsesCoreImageFilters = true }
        // AppKit filters the backdrop only inside a masking layer.
        if !layer.masksToBounds { layer.masksToBounds = true }
        layer.backgroundFilters = Backdrop.filters(drawn)
    }
}

/// The filter list and its box in the superlayer (nil: blur reads past the box).
struct BackdropDrawn: Equatable {
    var operations: [BackdropOperation]
    var box: CGRect?
}

enum Backdrop {
    /// Core Image's chain for `drawn`. Chrome reads the backdrop inside the
    /// border box and mirrors it past the edges: the box is scaled to a
    /// square, which `CIFourfoldReflectedTile` mirrors (its tile runs from
    /// its centre by its width), and scaled back. The Gaussian runs between
    /// the sRGB tone curves, as Chrome blurs encoded values.
    static func filters(_ drawn: BackdropDrawn) -> [CIFilter] {
        func filter(_ name: String, _ values: [String: Any] = [:]) -> CIFilter? {
            let f = CIFilter(name: name)
            for (key, value) in values { f?.setValue(value, forKey: key) }
            return f
        }
        func transform(_ t: CGAffineTransform) -> CIFilter? {
            let ns = NSAffineTransform()
            ns.transformStruct = NSAffineTransformStruct(m11: t.a, m12: t.b, m21: t.c, m22: t.d, tX: t.tx, tY: t.ty)
            return filter("CIAffineTransform", [kCIInputTransformKey: ns])
        }
        var chain: [CIFilter?] = []
        let blurs = drawn.operations.contains { if case .blur(let sigma) = $0 { return sigma > 0 }; return false }
        if blurs, let box = drawn.box, box.width > 0, box.height > 0 {
            let side = max(box.width, box.height)
            let square = CGAffineTransform(scaleX: side / box.width, y: side / box.height).translatedBy(x: -box.minX, y: -box.minY)
            let mirror = filter("CIFourfoldReflectedTile", [kCIInputCenterKey: CIVector(x: 0, y: 0), kCIInputWidthKey: Double(side),
                                                             kCIInputAngleKey: 0.0, "inputAcuteAngle": Double.pi / 2])
            chain = [transform(square), mirror, transform(square.inverted())]
        }
        chain.append(filter("CILinearToSRGBToneCurve"))
        for operation in drawn.operations {
            switch operation {
            case .blur(let sigma):
                chain.append(filter("CIGaussianBlur", [kCIInputRadiusKey: Double(sigma)]))
            case .saturate(let amount):
                // Filter Effects 1's saturation matrix, in encoded sRGB.
                // CIColorControls chooses its own grayscale weights. The
                // explicit matrix keeps CSS's weights, and its output must
                // clamp before a later blur sees it (amount may exceed one).
                let r = 0.213 * (1 - amount), g = 0.715 * (1 - amount), b = 0.072 * (1 - amount)
                chain.append(filter("CIColorMatrix", [
                    "inputRVector": CIVector(x: r + amount, y: g, z: b, w: 0),
                    "inputGVector": CIVector(x: r, y: g + amount, z: b, w: 0),
                    "inputBVector": CIVector(x: r, y: g, z: b + amount, w: 0)]))
                chain.append(filter("CIColorClamp", [
                    "inputMinComponents": CIVector(x: 0, y: 0, z: 0, w: 0),
                    "inputMaxComponents": CIVector(x: 1, y: 1, z: 1, w: 1)]))
            }
        }
        chain.append(filter("CISRGBToneCurveToLinear"))
        return chain.compactMap { $0 }
    }
}
#endif
