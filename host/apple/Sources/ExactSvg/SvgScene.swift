// @ref LLP 1055 D4, D7 — an `svg`'s scene as Core Animation layers, and CSS
// animations as `CAKeyframeAnimation`s. The Rust host sends the whole scene
// (host/apple/src/svg.rs): paths already flattened, paint resolved, dashes
// already scaled by `pathLength`, animations already lowered to key times,
// values and one cubic per segment. This file only builds layers from it, so
// iOS and macOS share it and no host parses SVG.
import CoreGraphics
import CoreText
import Foundation
import QuartzCore
import ExactAnimations
import ExactCore
import ExactKit
import ExactEffects

/// No implicit animations: a model change is immediate, as in CSS.
private final class Still: NSObject, CAAction {
    static let shared = Still()
    func run(forKey event: String, object anObject: Any, arguments dict: [AnyHashable: Any]?) {}
}
private final class StillDelegate: NSObject, CALayerDelegate {
    static let shared = StillDelegate()
    func action(for layer: CALayer, forKey event: String) -> CAAction? { Still.shared }
}

private func still<L: CALayer>(_ layer: L) -> L {
    layer.delegate = StillDelegate.shared
    if #available(iOS 26, macOS 26, tvOS 26, *) {
        layer.preferredDynamicRange = .standard
    }
    return layer
}

private func num(_ v: Any?) -> Double { (v as? NSNumber)?.doubleValue ?? 0 }
private func nums(_ v: Any?) -> [Double] { (v as? [Any])?.map(num) ?? [] }

/// A colour the host sent (`paintColor`).
private func color(_ v: Any?, dark: Bool, tint: PlatformColor? = nil) -> CGColor? { paintColor(v, dark: dark, tint: tint) }
private func path(_ v: Any?) -> CGPath { svgPath(v) }

private func affine(_ v: Any?) -> CGAffineTransform? {
    let t = nums(v)
    return t.count == 6 ? CGAffineTransform(a: t[0], b: t[1], c: t[2], d: t[3], tx: t[4], ty: t[5]) : nil
}

/// One `svg` view's scene: a content-box layer whose sublayer transform is
/// the view box, a `CAShapeLayer` per shape, a `CALayer` per `g` and nested
/// `svg`, and a pair of layers around an element with a transform (LLP
/// 1055.000 D5): the outer takes the individual properties, the inner the
/// `transform` list, both about the transform origin. Every container's
/// anchor is its bounds' origin, so a sublayer transform applies from there.
final class SvgScene {
    let root = still(CALayer())
    #if os(macOS)
    // The flipped bounds and scene transform belong to the layer rendered
    // by an offscreen island, as they do on the displayed SVG.
    private var content: CALayer { root }
    #else
    private let content = still(CALayer())
    #endif
    #if os(iOS) || os(tvOS)
    private let blended = still(CALayer())
    private var blendKey: Int?
    private var unownedBlendMotion = false
    let blends = SvgBlend()
    private var synchronousFilters = false
    #endif
    /// An island caller renders the layers itself, without a second bitmap.
    var rasterizing = false
    var layers: [Int: CALayer] = [:]
    /// The transform pair around an element, by id.
    private var wrappers: [Int: (outer: CALayer, inner: CALayer)] = [:]
    /// The transform animations each wrapper plays, for the agent clock's re-seek.
    private var wrapSpecs: [Int: [CssAnimation]] = [:]
    private var wrapInstalled: [Int: [String: Int]] = [:]
    private var installed: [Int: [String: Int]] = [:]
    /// Each masked element's mask island, by the digest of what drew it.
    var islands: [Int: (key: Int, layer: CALayer)] = [:]
    /// Each filtered element's picture, by the digest of what drew it.
    var pictures: [Int: (key: Int, layer: CALayer)] = [:]
    /// Interactive SVG elements in document order and lookup by logical node id (LLP 1055.000 D17).
    var interactive: [SvgInteractiveItem] = []
    var interactiveByNode: [UInt32: Int] = [:]
    let focusOverlay = SvgFocusOverlay()
    private var specs: [Int: [CssAnimation]] = [:]
    /// The view's device pixels per unit, for the parts drawn as pixels
    /// (`SvgHost.pixels`).
    var scale: CGFloat = 2
    /// The presenter's fonts, for SVG text (LLP 1055.000 D11).
    var fonts: SvgText.Fonts?
    /// The view's tint, which a paint naming it resolves by (`AccentColor`
    /// under an authored `accent-color`, LLP 1116.001 D2); nil on macOS.
    var tint: PlatformColor?
    /// For hit testing (LLP 1055.000 D17): each element layer's node and
    /// parent element, whether it takes presses or hover, whether hits pass
    /// it by, and each hit-testable shape's or text run's computed CSS cursor.
    var node: [ObjectIdentifier: (uid: Int, node: UInt32)] = [:]
    private var parentOf: [Int: Int] = [:]
    private var nodeOf: [Int: UInt32] = [:]
    private var pressable: Set<Int> = []
    private var hoverable: Set<Int> = []
    private var hoverNodes: Set<UInt32> = []
    var passes: Set<Int> = []
    /// Container elements (`<g>`, `<use>`, nested `<svg>`) with `pointer-events: bounding-box`.
    var groupBounds: Set<Int> = []
    enum HitPaint {
        case paints(fill: Bool, stroke: Bool)
        case boundingBox
        case localBoundingBox(rect: CGRect, inv: CGAffineTransform)
        case emptyBoundingBox
    }
    private var cursorOf: [Int: String] = [:]
    var textRuns: [ObjectIdentifier: (cursor: String, passes: Bool, cells: CGRect)] = [:]
    private var cursors: Set<String> = []
    var painted: [Int: HitPaint] = [:]
    /// A filter's unpainted content keeps its geometry and element ancestry
    /// for hits; the picture's pixels and region do not affect them (D17).
    var filterShapes: [Int: CALayer] = [:]
    /// A system font where no presenter's fonts are known.
    static let systemFonts: SvgText.Fonts = { size, _, _, _ in CTFontCreateUIFontForLanguage(.system, size, nil) ?? CTFontCreateWithName("Helvetica" as CFString, size, nil) }

    /// The content box when the `svg` clips to it: an island over the cap
    /// renders only what can show there (`FilterExtent.extent`).
    var clipped: CGRect?
    /// Content box in `root`'s coordinates and cached hit-testable model-layer extent.
    var sceneBox = CGRect.zero
    private var hitExtent: CGRect?

    /// Drawn by a `CARenderer` (a live filter picture's sub-scene): the
    /// instant its next render draws at, which its held animations are placed
    /// from, so each draws exactly where it is held (LLP 1003.001 D4).
    var offscreen: CFTimeInterval?

    init() {
        root.masksToBounds = false; root.anchorPoint = .zero
        #if !os(macOS)
        content.anchorPoint = .zero
        root.addSublayer(content)
        #endif
        #if os(iOS) || os(tvOS)
        blended.anchorPoint = .zero
        #endif
    }

    func render(in ctx: CGContext) -> Bool {
        #if os(iOS) || os(tvOS)
        if blends.contains(content) { return !unownedBlendMotion && blends.canCapture(content) && blends.draw(content, in: ctx) }
        #endif
        renderUnblended(in: ctx)
        return true
    }

    func renderUnblended(in ctx: CGContext) {
        content.render(in: ctx)
    }

    #if os(iOS) || os(tvOS)
    /// Filtered pictures that follow a changing input on the GPU, by element.
    private var live: [Int: SvgFilterLive] = [:]
    #endif

    /// A shown filtered picture whose input changed: on iOS, the same layer
    /// redrawn on the GPU after this commit (`SvgFilterLive`); `nil` for a
    /// first picture, or a chain or host the GPU path does not take.
    private func follow(_ id: Int, _ fl: [String: Any], k: CGFloat, dark: Bool, clock: Double?) -> CALayer? {
        #if os(iOS) || os(tvOS)
        guard !synchronousFilters else { forget(id); return nil }
        // A picture whose content animates follows it from its first frame:
        // its animations play in its sub-scene (`svg_lower::in_picture`).
        let animated = SvgFilterLive.animated(fl["c"] as Any)
        guard pictures[id] != nil || animated, SvgFilterLive.takes(fl),
              let e = SvgIsland.filterExtent(fl, k: k, seen: seen(fl)), e.gpu else { return nil }
        let shown = pictures[id]?.layer ?? {
            let l = CALayer()
            l.actions = ["contents": NSNull(), "bounds": NSNull(), "position": NSNull(), "contentsRect": NSNull()]
            l.anchorPoint = .zero
            return l
        }()
        let picture = live[id].flatMap { $0.layer === shown ? $0 : nil } ?? SvgFilterLive(layer: shown)
        live[id] = picture
        picture.update(els: fl["c"] as? [Any] ?? [], rect: e.rect, w: e.w, h: e.h, k: e.k, program: e.program,
                       dark: dark, fonts: fonts ?? SvgScene.systemFonts, clock: clock, now: pictures[id] == nil)
        return shown
        #else
        return nil
        #endif
    }

    private func forget(_ id: Int) {
        #if os(iOS) || os(tvOS)
        live.removeValue(forKey: id)?.stop()
        #endif
    }

    /// Lone drop shadows by element: the region's clip and the layer
    /// casting the shadow, which holds the element.
    var shadows: [Int: (clip: CALayer, cast: CALayer)] = [:]

    /// A filter that is one `feDropShadow` (or CSS `drop-shadow()`) of the
    /// element, as Core Animation's shadow says it: `shadowRadius` is the
    /// Gaussian's σ, in the element's user space as the offset is. Its
    /// colour space (`color-interpolation-filters`) changes only how the
    /// element's antialiased edge blends over its own shadow.
    static func dropShadow(_ fl: [String: Any]) -> (region: CGRect, sigma: CGFloat, offset: CGSize, color: CGColor, opacity: Float)? {
        FilterProgram.dropShadow(program: nums(fl["p"]))
    }
    /// Each shape's last drawn spec, hashed (with the appearance and the
    /// scale its parts are drawn at): a scene applied again redraws only the
    /// shapes that changed. A live filter picture's sub-scene is applied on
    /// every frame of the animation inside it, and redrawing its unchanged
    /// gradient card was most of that (467 ms/s on the M1 iPad Pro).
    private var drawn: [Int: Int] = [:]
    private var drawnSimple: [Int: UInt64] = [:]
    private var hadComplexScene = false
    /// Plain `CAShapeLayer`s kept across `park()` so recycled rows with identical shapes skip `CGPath` and layer rebuilds.
    private var recycledShapes: [(digest: Int?, simpleDigest: UInt64?, layer: CAShapeLayer, painted: HitPaint)] = []

    private static let lineCaps: [CAShapeLayerLineCap] = [.butt, .round, .square]
    private static let lineJoins: [CAShapeLayerLineJoin] = [.miter, .round, .bevel]

    private static func hashTint(_ tint: PlatformColor?, into h: inout Hasher) {
        guard let tint else { h.combine(0 as UInt8); return }
        h.combine(1 as UInt8)
        let cg = tint.cgColor
        h.combine(cg.colorSpace?.name as String?)
        if let comps = cg.components {
            h.combine(comps.count)
            for c in comps { h.combine(c) }
        } else {
            h.combine(cg.hashValue)
        }
    }

    private static let knownShapeKeys = [
        "bb", "bl", "cap", "cl", "cs", "dash", "f", "fl", "h", "hp", "inv",
        "iso", "join", "mk", "ml", "o", "p", "ph", "pn", "po", "pos",
        "rule", "s", "tf", "w",
    ]

    private static let nonPaintKeys: Set<String> = ["a", "id", "n", "hv", "cu", "fc", "blh", "ti", "eid", "tid", "lb"]

    private func shapeDigest(_ e: [String: Any], dark: Bool, hitOnly: Bool) -> Int {
        var h = Hasher()
        var ignored = 0
        for k in Self.nonPaintKeys where e[k] != nil { ignored += 1 }
        var matched = 0
        for k in Self.knownShapeKeys {
            if let v = e[k] {
                h.combine(k)
                CssAnimations.digest(v, into: &h)
                matched += 1
            }
        }
        if matched != e.count - ignored {
            h = Hasher()
            for k in e.keys.sorted() where !Self.nonPaintKeys.contains(k) { h.combine(k); CssAnimations.digest(e[k], into: &h) }
        }
        h.combine(dark); h.combine(scale); Self.hashTint(tint, into: &h); h.combine(hitOnly)
        return h.finalize()
    }

    /// Whether shape `id` must be drawn from `e`: it changed, or is new.
    private func drew(_ id: Int, _ e: [String: Any], dark: Bool, hitOnly: Bool) -> Bool {
        let d = shapeDigest(e, dark: dark, hitOnly: hitOnly)
        if drawn[id] == d { return false }
        drawn[id] = d
        return true
    }

    /// What of an island's user space can show: the clipping content box
    /// through the inverse of the island's `m` (user space to that box).
    private func seen(_ spec: [String: Any]) -> CGRect? {
        let m = nums(spec["m"])
        guard let clipped, m.count == 6, m[0] * m[3] - m[1] * m[2] != 0 else { return nil }
        return clipped.applying(CGAffineTransform(a: m[0], b: m[1], c: m[2], d: m[3], tx: m[4], ty: m[5]).inverted())
    }

    /// Build or update the layers from a scene; unchanged animations keep
    /// running. The root stays where `SvgHost.place` put it.
    func apply(_ scene: [String: Any], dark: Bool, clock: Double?) {
        hadComplexScene = true
        if !drawnSimple.isEmpty { drawnSimple.removeAll(keepingCapacity: true) }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        let box = nums(scene["box"])
        sceneBox = box.count == 4 ? CGRect(x: 0, y: 0, width: box[2], height: box[3]) : .zero
        clipped = scene["clip"] != nil && box.count == 4 ? sceneBox : nil
        let t = nums(scene["t"])
        root.isHidden = t.count != 6
        if t.count == 6 { content.sublayerTransform = CATransform3DMakeAffineTransform(CGAffineTransform(a: t[0], b: t[1], c: t[2], d: t[3], tx: t[4], ty: t[5])) }
        #if os(iOS) || os(tvOS)
        content.opacity = 1
        unownedBlendMotion = SvgFilterLive.animated(scene)
        synchronousFilters = rasterizing || (SvgBlend.requested(scene) && !unownedBlendMotion)
        blends.styles = [:]
        #endif
        interactive.removeAll(keepingCapacity: true)
        interactiveByNode.removeAll(keepingCapacity: true)
        var alive: Set<Int> = []
        var seenInteractive: Set<UInt32> = []
        attach(scene["els"] as? [Any] ?? [], to: content, dark: dark, clock: clock, alive: &alive, seenInteractive: &seenInteractive)
        for (id, layer) in layers where !alive.contains(id) {
            if let subs = layer.sublayers { for sub in subs { textRuns.removeValue(forKey: ObjectIdentifier(sub)) } }
            layer.removeAllAnimations(); layer.removeFromSuperlayer()
            layers.removeValue(forKey: id); installed.removeValue(forKey: id); specs.removeValue(forKey: id); islands.removeValue(forKey: id); pictures.removeValue(forKey: id); forget(id); drawn.removeValue(forKey: id)
            if let pair = shadows.removeValue(forKey: id) { pair.clip.removeFromSuperlayer() }
            if let pair = wrappers.removeValue(forKey: id) { pair.outer.removeFromSuperlayer() }
            wrapSpecs.removeValue(forKey: id); wrapInstalled.removeValue(forKey: id)
            node.removeValue(forKey: ObjectIdentifier(layer)); parentOf.removeValue(forKey: id)
            nodeOf.removeValue(forKey: id); pressable.remove(id); hoverable.remove(id); passes.remove(id); groupBounds.remove(id)
            cursorOf.removeValue(forKey: id)
            painted.removeValue(forKey: id)
            filterShapes.removeValue(forKey: id)?.removeFromSuperlayer()
        }
        if !recycledShapes.isEmpty {
            for entry in recycledShapes { entry.layer.removeFromSuperlayer() }
            recycledShapes.removeAll(keepingCapacity: true)
        }
        refreshPointerSummary()
        refreshFocusRing()
        #if os(iOS) || os(tvOS)
        if !rasterizing, blends.contains(content) {
            var h = Hasher()
            CssAnimations.digest(scene, into: &h)
            h.combine(scale); h.combine(dark); Self.hashTint(tint, into: &h)
            let key = h.finalize()
            if blendKey != key {
                blended.contents = nil; blendKey = nil
                let area = clipped ?? blends.bounds(content).integral
                if !unownedBlendMotion, blends.canCapture(content),
                   let e = FilterExtent.extent(area, k: scale, seen: clipped),
                   let image = blends.bitmap(content, rect: e.rect, w: e.w, h: e.h)?.makeImage() {
                    blended.bounds = CGRect(origin: .zero, size: e.rect.size)
                    blended.position = e.rect.origin
                    blended.contents = image; blendKey = key
                }
            }
            if blended.superlayer !== root { root.addSublayer(blended) }
            if blended.contents != nil { content.opacity = 0 } // Keep hit geometry.
            else { SvgBlend.unavailable() }
        } else {
            blended.removeFromSuperlayer(); blended.contents = nil; blendKey = nil
        }
        #endif
    }

    /// Fast typed path for `OP_SVG_SIMPLE`: flat static shape scenes with no
    /// groups, filters, masks, clips, blend modes, transforms, or animations.
    func applySimple(_ scene: SimpleSvgScene, dark: Bool) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        sceneBox = CGRect(origin: .zero, size: scene.box.size)
        clipped = scene.clip ? sceneBox : nil
        if let view = scene.view {
            if root.isHidden { root.isHidden = false }
            let t = CATransform3DMakeAffineTransform(view)
            if !CATransform3DEqualToTransform(content.sublayerTransform, t) { content.sublayerTransform = t }
        } else if !root.isHidden {
            root.isHidden = true
        }
        let resetComplex = hadComplexScene
        if resetComplex {
            hadComplexScene = false
            drawn.removeAll(keepingCapacity: true)
            #if os(iOS) || os(tvOS)
            if content.opacity != 1 { content.opacity = 1 }
            unownedBlendMotion = false
            synchronousFilters = false
            blends.styles.removeAll(keepingCapacity: true)
            blended.removeFromSuperlayer(); blended.contents = nil; blendKey = nil
            for l in live.values { l.stop() }
            live.removeAll(keepingCapacity: true)
            #endif
            for pair in wrappers.values { pair.outer.removeAllAnimations(); pair.outer.removeFromSuperlayer() }
            wrappers.removeAll(keepingCapacity: true); wrapSpecs.removeAll(keepingCapacity: true); wrapInstalled.removeAll(keepingCapacity: true)
            for pair in shadows.values { pair.clip.removeFromSuperlayer() }
            shadows.removeAll(keepingCapacity: true)
            if !textRuns.isEmpty { textRuns.removeAll(keepingCapacity: true) }
            for f in filterShapes.values { f.removeFromSuperlayer() }
            filterShapes.removeAll(keepingCapacity: true)
            islands.removeAll(keepingCapacity: true); pictures.removeAll(keepingCapacity: true)
            installed.removeAll(keepingCapacity: true); specs.removeAll(keepingCapacity: true)
            groupBounds.removeAll(keepingCapacity: true)
        }
        var alive = Set<Int>(minimumCapacity: scene.shapes.count)
        var order: [CALayer] = []
        order.reserveCapacity(scene.shapes.count)
        let darkSalt: UInt64 = dark ? 0x9E37_79B9_7F4A_7C15 : 0
        for s in scene.shapes {
            let id = s.uid
            alive.insert(id)
            parentOf[id] = nil
            nodeOf[id] = s.node
            if s.pressable { pressable.insert(id) } else { pressable.remove(id) }
            if s.hoverable { hoverable.insert(id) } else { hoverable.remove(id) }
            if s.passes { passes.insert(id) } else { passes.remove(id) }
            cursorOf[id] = "auto"
            let key = s.digest ^ darkSalt
            let shape: CAShapeLayer
            var needsDraw = true
            if let existing = layers[id] as? CAShapeLayer {
                shape = existing
                if !resetComplex, drawnSimple[id] == key { needsDraw = false }
            } else {
                if let old = layers[id] {
                    node.removeValue(forKey: ObjectIdentifier(old))
                    old.removeFromSuperlayer()
                }
                if !recycledShapes.isEmpty {
                    if let hit = recycledShapes.firstIndex(where: { $0.simpleDigest == key }) {
                        let reused = recycledShapes.remove(at: hit)
                        shape = reused.layer
                        drawnSimple[id] = key
                        painted[id] = s.hitBounds ? .boundingBox : .paints(fill: s.hitFill, stroke: s.hitStroke)
                        needsDraw = false
                    } else {
                        let reused = recycledShapes.removeLast()
                        shape = reused.layer
                    }
                } else {
                    shape = still(CAShapeLayer())
                }
                layers[id] = shape
            }
            if shape.opacity != s.opacity { shape.opacity = s.opacity }
            if needsDraw {
                shape.path = scene.makePath(for: s)
                if shape.position != s.position { shape.position = s.position }
                shape.fillColor = s.fill.cgColor(dark: dark)
                shape.strokeColor = s.stroke.cgColor(dark: dark)
                if s.stroke.isSet || s.hitStroke {
                    shape.lineWidth = s.lineWidth
                    shape.lineCap = Self.lineCaps[Int(s.lineCap)]
                    shape.lineJoin = Self.lineJoins[Int(s.lineJoin)]
                    shape.miterLimit = s.miterLimit
                } else if shape.lineWidth != 0 {
                    shape.lineWidth = 0
                }
                let rule: CAShapeLayerFillRule = s.evenOdd ? .evenOdd : .nonZero
                if shape.fillRule != rule { shape.fillRule = rule }
                if shape.lineDashPattern != nil { shape.lineDashPattern = nil }
                if shape.lineDashPhase != 0 { shape.lineDashPhase = 0 }
                if shape.sublayers?.isEmpty == false { shape.sublayers?.forEach { $0.removeFromSuperlayer() } }
                if shape.mask != nil { shape.mask = nil }
                if !shape.affineTransform().isIdentity { shape.setAffineTransform(.identity) }
                if resetComplex { shape.removeAllAnimations() }
                drawnSimple[id] = key
            }
            painted[id] = s.hitBounds ? .boundingBox : .paints(fill: s.hitFill, stroke: s.hitStroke)
            node[ObjectIdentifier(shape)] = (id, s.node)
            order.append(shape)
        }
        if layers.count > alive.count {
            for (id, layer) in layers where !alive.contains(id) {
                layer.removeAllAnimations(); layer.removeFromSuperlayer()
                layers.removeValue(forKey: id); drawn.removeValue(forKey: id); drawnSimple.removeValue(forKey: id)
                node.removeValue(forKey: ObjectIdentifier(layer)); parentOf.removeValue(forKey: id)
                nodeOf.removeValue(forKey: id); pressable.remove(id); hoverable.remove(id); passes.remove(id); groupBounds.remove(id)
                cursorOf.removeValue(forKey: id)
                painted.removeValue(forKey: id)
            }
        }
        if !recycledShapes.isEmpty {
            for entry in recycledShapes { entry.layer.removeFromSuperlayer() }
            recycledShapes.removeAll(keepingCapacity: true)
        }
        let current = content.sublayers
        var sameOrder = (current?.count ?? 0) == order.count
        if sameOrder, let current {
            for i in order.indices where current[i] !== order[i] { sameOrder = false; break }
        }
        if !sameOrder {
            for layer in order { layer.removeFromSuperlayer() }
            for layer in order { content.addSublayer(layer) }
        }
        recordSimpleInteractive(scene.shapes)
        refreshPointerSummary()
        refreshFocusRing()
        if resetComplex { root.applyColorRange(limit: nil, deep: true) }
    }

    private func refreshPointerSummary() {
        hoverNodes.removeAll(keepingCapacity: true)
        for uid in hoverable { if let id = nodeOf[uid] { hoverNodes.insert(id) } }
        cursors.removeAll(keepingCapacity: true)
        for (uid, name) in cursorOf where !passes.contains(uid) { cursors.insert(name) }
        for run in textRuns.values where !run.passes { cursors.insert(run.cursor) }
        var extent = paintedExtent(of: root)
        if let clipped { extent = extent.intersection(clipped) }
        if !extent.isNull, !extent.isEmpty,
           extent.minX.isFinite, extent.minY.isFinite,
           extent.maxX.isFinite, extent.maxY.isFinite {
            hitExtent = extent
        } else {
            hitExtent = nil
        }
    }

    var hasHover: Bool { !hoverable.isEmpty }
    func containsHover(_ element: UInt32) -> Bool { hoverNodes.contains(element) }
    func hasShapeCursor(rootCursor: String) -> Bool {
        if cursors.contains(where: { $0 != rootCursor }) { return true }
        // Unclipped overflow with a non-auto root cursor exceeds AppKit's bounds cursor rect.
        guard clipped == nil, rootCursor != "auto" else { return false }
        if let extent = hitExtent,
           extent.minX < sceneBox.minX || extent.minY < sceneBox.minY
            || extent.maxX > sceneBox.maxX || extent.maxY > sceneBox.maxY {
            return true
        }
        return hasAnimatedHitOverflow()
    }

    private func hitRoot(at point: CGPoint) -> (uid: Int, cursor: String)? {
        guard let host = root.superlayer else { return nil }
        let p = SvgScene.convert(point, from: host, to: root)
        if let clipped, !clipped.contains(p) { return nil }
        return hit(root, p)
    }

    func hits(at point: CGPoint) -> Bool {
        hitRoot(at: point) != nil
    }

    /// Hit-testable extent of this scene in its host layer's coordinates, or `nil` when empty.
    func paintedBounds() -> CGRect? {
        guard let host = root.superlayer else { return nil }
        var extent = hitExtent ?? .null
        if let animated = animatedHitExtent() { extent = extent.union(animated) }
        guard !extent.isNull, !extent.isEmpty else { return nil }
        return host.convert(extent, from: root)
    }

    static func strokeReach(_ shape: CAShapeLayer, lineWidth: CGFloat) -> CGFloat {
        let miter = shape.lineJoin == .miter ? shape.miterLimit : 1
        let cap: CGFloat = shape.lineCap == .square ? 2.squareRoot() : 1
        return max(0, lineWidth) / 2 * max(1, miter, cap)
    }

    /// Model-layer hit-testable extent in `layer`'s coordinates (never mixes presentation and model trees).
    private func paintedExtent(of layer: CALayer) -> CGRect {
        if layer.isHidden { return .null }
        let oid = ObjectIdentifier(layer)
        let mine = node[oid]
        if let mine, passes.contains(mine.uid) { return .null }
        if let mine, let content = filterShapes[mine.uid] ?? shadows[mine.uid]?.cast {
            let child = paintedExtent(of: content)
            guard !child.isNull, !child.isEmpty else { return .null }
            var mapped = layer.convert(child, from: content)
            if layer.masksToBounds, !mapped.isNull { mapped = mapped.intersection(layer.bounds) }
            return mapped
        }
        var rect = CGRect.null
        if let shape = layer as? CAShapeLayer, let mine, let paint = painted[mine.uid] {
            switch paint {
            case .emptyBoundingBox, .paints(fill: false, stroke: false):
                break
            case .localBoundingBox(let local, let inv):
                if !local.isNull, inv.a * inv.d - inv.b * inv.c != 0 {
                    rect = rect.union(local.applying(inv.inverted()))
                }
            case .boundingBox:
                if let path = shape.path, !path.isEmpty {
                    let box = path.boundingBoxOfPath
                    if !box.isNull { rect = rect.union(box) }
                }
            case .paints(_, let stroke):
                if let path = shape.path, !path.isEmpty {
                    var box = path.boundingBoxOfPath
                    if !box.isNull {
                        if stroke {
                            let reach = Self.strokeReach(shape, lineWidth: shape.lineWidth)
                            if reach > 0 { box = box.insetBy(dx: -reach, dy: -reach) }
                        }
                        rect = rect.union(box)
                    }
                }
            }
        }
        if let run = textRuns[oid], !run.passes, !run.cells.isEmpty {
            rect = rect.union(run.cells)
        }
        for sub in layer.sublayers ?? [] where sub !== layer.mask {
            let child = paintedExtent(of: sub)
            if !child.isNull, !child.isEmpty {
                let mapped = layer.convert(child, from: sub)
                if !mapped.isNull, !mapped.isEmpty { rect = rect.union(mapped) }
            }
        }
        if let mine, groupBounds.contains(mine.uid) {
            let box = objectBounds(of: layer, presented: false)
            if !box.isNull { rect = rect.union(box) }
        }
        if layer.masksToBounds, !rect.isNull { rect = rect.intersection(layer.bounds) }
        return rect
    }

    /// SVG 2 §8.10 object bounding box of all descendant elements in `layer`'s coordinates
    /// (including `pointer-events: none` descendants, which still contribute to a container's bbox).
    /// A box with no width or no height (a horizontal line's) still counts in a union.
    func objectBounds(of layer: CALayer, presented: Bool) -> CGRect {
        let shown = (presented && layer.hasHitAnimation) ? (layer.presentation() ?? layer) : layer
        if shown.isHidden { return .null }
        let oid = ObjectIdentifier(layer)
        // A text run's box is its character cells, spaces included, not its glyph outlines.
        if let run = textRuns[oid] { return run.cells.isEmpty ? .null : run.cells }
        let mine = node[oid]
        if let mine, let content = filterShapes[mine.uid] ?? shadows[mine.uid]?.cast {
            let child = objectBounds(of: content, presented: presented)
            guard !child.isNull else { return .null }
            return presented ? Self.convertRect(child, from: content, to: layer) : layer.convert(child, from: content)
        }
        if let shape = layer as? CAShapeLayer {
            let drawn = (shown as? CAShapeLayer) ?? shape
            if let mine, case .localBoundingBox(let local, let inv) = painted[mine.uid] {
                if !local.isNull, inv.a * inv.d - inv.b * inv.c != 0 {
                    return local.applying(inv.inverted())
                }
                return .null
            }
            if let path = drawn.path, !path.isEmpty {
                let box = path.boundingBoxOfPath
                return box.isNull ? .null : box
            }
            return .null
        }
        var rect = CGRect.null
        for sub in layer.sublayers ?? [] where sub !== layer.mask {
            let child = objectBounds(of: sub, presented: presented)
            if !child.isNull {
                let mapped = presented ? Self.convertRect(child, from: sub, to: layer) : layer.convert(child, from: sub)
                if !mapped.isNull { rect = rect.union(mapped) }
            }
        }
        return rect
    }

    /// Whether any layer or clip mask in this scene currently carries a presented hit-geometry animation.
    func hasPresentedHitAnimation() -> Bool {
        Self.layerHasPresentedHitAnimation(root)
    }

    private static func layerHasPresentedHitAnimation(_ layer: CALayer) -> Bool {
        if layer.hasHitAnimation { return true }
        if let mask = layer.mask, layerHasPresentedHitAnimation(mask) { return true }
        for sub in layer.sublayers ?? [] where sub !== layer.mask {
            if layerHasPresentedHitAnimation(sub) { return true }
        }
        return false
    }

    /// The node a press at `point` (the host view's coordinates) goes to:
    /// the topmost element painted there (its fill, or its stroke's
    /// outline), then up to the nearest one with a press handler
    /// (LLP 1055.000 D17). `nil` when none takes it.
    func target(at point: CGPoint) -> UInt32? {
        guard !pressable.isEmpty else { return nil }
        var hit = hitRoot(at: point)?.uid
        while let uid = hit {
            if pressable.contains(uid) { return nodeOf[uid] }
            hit = parentOf[uid] ?? nil
        }
        return nil
    }

    /// One hit test at `point` (the host view's coordinates): innermost-first
    /// hoverable element ids from the hit element up, and the hit element's
    /// computed CSS cursor keyword (`nil` when no element is hit).
    func pointerHit(at point: CGPoint) -> (hover: [UInt32], cursor: String?) {
        guard let found = hitRoot(at: point) else { return ([], nil) }
        var ids: [UInt32] = []
        if !hoverable.isEmpty {
            var seen: Set<UInt32> = []
            var cur: Int? = found.uid
            while let uid = cur {
                if hoverable.contains(uid), let id = nodeOf[uid], seen.insert(id).inserted {
                    ids.append(id)
                }
                cur = parentOf[uid] ?? nil
            }
        }
        return (ids, found.cursor)
    }

    /// Convert `p` from `from` to `to` using Core Animation's presentation
    /// layers when either layer carries a hit-geometry animation; otherwise
    /// read the fresh model layers so synchronous scene updates never see stale
    /// pre-flush geometry.
    static func convert(_ p: CGPoint, from: CALayer, to: CALayer) -> CGPoint {
        if (from.hasHitAnimation || to.hasHitAnimation), let fp = from.presentation(), let tp = to.presentation() {
            return tp.convert(p, from: fp)
        }
        return to.convert(p, from: from)
    }

    /// The topmost element layer under `p` (in `layer`'s presented coordinates)
    /// and its computed CSS cursor keyword. `layer` stays the model layer so
    /// identity tables (`node`, `textRuns`, filters) resolve without copying.
    private func hit(_ layer: CALayer, _ p: CGPoint) -> (uid: Int, cursor: String)? {
        let shown = layer.hasHitAnimation ? (layer.presentation() ?? layer) : layer
        // Opacity does not change a hit (SVG 2 pointer-events); hiding does.
        if shown.isHidden { return nil }
        let oid = ObjectIdentifier(layer)
        let mine = node[oid]
        let island = mine.flatMap { islands[$0.uid]?.layer }
        if let mask = layer.mask, !SvgScene.covers(mask, SvgScene.convert(p, from: layer, to: mask), ignoring: island) { return nil }
        if shown.masksToBounds, !shown.bounds.contains(p) { return nil }
        if let mine, passes.contains(mine.uid) { return nil }
        if let mine, let content = filterShapes[mine.uid] ?? shadows[mine.uid]?.cast {
            return hit(content, SvgScene.convert(p, from: layer, to: content))
        }
        if let shape = layer as? CAShapeLayer, let mine, let paint = painted[mine.uid] {
            let drawn = (shown as? CAShapeLayer) ?? shape
            let matched: Bool
            switch paint {
            case .boundingBox:
                matched = SvgScene.inBounds(drawn, at: p)
            case .localBoundingBox(let rect, let inv):
                let q = p.applying(inv)
                matched = q.x >= rect.minX && q.x <= rect.maxX && q.y >= rect.minY && q.y <= rect.maxY
            case .emptyBoundingBox:
                matched = false
            case .paints(let fill, let stroke):
                matched = SvgScene.paints(drawn, at: p, fill: fill, stroke: stroke)
            }
            return matched ? (mine.uid, cursorOf[mine.uid] ?? "auto") : nil
        }
        for sub in (layer.sublayers ?? []).reversed() where sub !== layer.mask {
            // A text run's glyph layers hit as their element, keeping the run's own cursor.
            if let found = hit(sub, SvgScene.convert(p, from: layer, to: sub)) {
                return found.uid == -1 ? (mine?.uid ?? -1, found.cursor) : found
            }
        }
        if let mine, groupBounds.contains(mine.uid) {
            let box = objectBounds(of: layer, presented: true)
            if !box.isNull, p.x >= box.minX && p.x <= box.maxX && p.y >= box.minY && p.y <= box.maxY {
                return (mine.uid, cursorOf[mine.uid] ?? "auto")
            }
        }
        if let run = textRuns[oid] {
            if run.passes || run.cells.isEmpty { return nil }
            let r = run.cells
            if p.x >= r.minX && p.x <= r.maxX && p.y >= r.minY && p.y <= r.maxY {
                return (mine?.uid ?? -1, run.cursor)
            }
            return nil
        }
        if let shape = layer as? CAShapeLayer {
            let drawn = (shown as? CAShapeLayer) ?? shape
            if SvgScene.paints(drawn, at: p, fill: shape.fillColor != nil, stroke: shape.strokeColor != nil) {
                return (mine?.uid ?? -1, mine.flatMap { cursorOf[$0.uid] } ?? "auto")
            }
        }
        return nil
    }

    /// Whether `p` lies inside the shape's tight path bounding box (`pointer-events: bounding-box`).
    private static func inBounds(_ shape: CAShapeLayer, at p: CGPoint) -> Bool {
        guard let path = shape.path, !path.isEmpty else { return false }
        let box = path.boundingBoxOfPath
        guard !box.isNull else { return false }
        return p.x >= box.minX && p.x <= box.maxX && p.y >= box.minY && p.y <= box.maxY
    }

    /// Whether a shape layer paints `p`: its fill, or its stroke's outline
    /// (caps, joins and dashes as Core Graphics strokes them).
    private static func paints(_ shape: CAShapeLayer, at p: CGPoint, fill: Bool, stroke: Bool) -> Bool {
        guard let path = shape.path else { return false }
        if fill, path.contains(p, using: shape.fillRule == .evenOdd ? .evenOdd : .winding) { return true }
        guard stroke, shape.lineWidth > 0 else { return false }
        var line = path
        if let dash = shape.lineDashPattern, !dash.isEmpty {
            line = path.copy(dashingWithPhase: shape.lineDashPhase, lengths: dash.map { CGFloat($0.doubleValue) })
        }
        let cap: CGLineCap = shape.lineCap == .round ? .round : shape.lineCap == .square ? .square : .butt
        let join: CGLineJoin = shape.lineJoin == .round ? .round : shape.lineJoin == .bevel ? .bevel : .miter
        return line.copy(strokingWithWidth: shape.lineWidth, lineCap: cap, lineJoin: join, miterLimit: shape.miterLimit).contains(p)
    }

    /// Clip paths intersect; a mask island at the end of the chain does
    /// not restrict hits, even where its coverage is zero.
    static func covers(_ mask: CALayer, _ p: CGPoint, ignoring island: CALayer?) -> Bool {
        if mask === island { return true }
        if let inner = mask.mask, !covers(inner, convert(p, from: mask, to: inner), ignoring: island) { return false }
        return (mask.sublayers ?? []).contains { sub in
            guard let s = sub as? CAShapeLayer else { return false }
            let drawn = sub.hasHitAnimation ? ((sub.presentation() as? CAShapeLayer) ?? s) : s
            guard let path = drawn.path else { return false }
            return path.contains(convert(p, from: mask, to: sub), using: drawn.fillRule == .evenOdd ? .evenOdd : .winding)
        }
    }

    /// Re-seek every animation to an agent-owned clock (or back to real time).
    func seek(clock: Double?, force: Bool = false) {
        if force { installed = [:]; wrapInstalled = [:] }
        for (id, list) in specs { if let layer = layers[id] { CssAnimations.apply(list, to: layer, clock: clock, installed: &installed[id, default: [:]], offscreen: offscreen) } }
        for (id, list) in wrapSpecs { if let outer = wrappers[id]?.outer { CssAnimations.apply(list, to: outer, clock: clock, installed: &wrapInstalled[id, default: [:]], offscreen: offscreen) } }
        #if os(iOS) || os(tvOS)
        for l in live.values { l.seek(clock) }
        #endif
    }

    /// Parked (`NodePool`): stop animations and hide the root while keeping
    /// plain shape layers and their `drawn` digests warm for the next recycled row.
    func park() {
        recycledShapes.removeAll(keepingCapacity: true)
        for (id, layer) in layers {
            layer.removeAllAnimations()
            if let shape = layer as? CAShapeLayer, shape.superlayer === content, shape.mask == nil,
               shape.sublayers?.isEmpty != false, wrappers[id] == nil, shadows[id] == nil,
               islands[id] == nil, pictures[id] == nil, filterShapes[id] == nil,
               let p = painted[id], drawn[id] != nil || drawnSimple[id] != nil {
                recycledShapes.append((drawn[id], drawnSimple[id], shape, p))
            } else {
                layer.removeFromSuperlayer()
            }
        }
        for pair in wrappers.values { pair.outer.removeAllAnimations(); pair.outer.removeFromSuperlayer() }
        for pair in shadows.values { pair.clip.removeFromSuperlayer() }
        for f in filterShapes.values { f.removeFromSuperlayer() }
        layers.removeAll(keepingCapacity: true)
        drawn.removeAll(keepingCapacity: true)
        drawnSimple.removeAll(keepingCapacity: true)
        painted.removeAll(keepingCapacity: true)
        installed.removeAll(keepingCapacity: true)
        specs.removeAll(keepingCapacity: true)
        wrappers.removeAll(keepingCapacity: true)
        wrapSpecs.removeAll(keepingCapacity: true)
        wrapInstalled.removeAll(keepingCapacity: true)
        islands.removeAll(keepingCapacity: true)
        pictures.removeAll(keepingCapacity: true)
        shadows.removeAll(keepingCapacity: true)
        filterShapes.removeAll(keepingCapacity: true)
        #if os(iOS) || os(tvOS)
        blended.removeFromSuperlayer(); blended.contents = nil; blendKey = nil; blends.styles.removeAll(keepingCapacity: true)
        for l in live.values { l.stop() }
        live.removeAll(keepingCapacity: true)
        #endif
        pressable.removeAll(keepingCapacity: true)
        hoverable.removeAll(keepingCapacity: true)
        hoverNodes.removeAll(keepingCapacity: true)
        passes.removeAll(keepingCapacity: true)
        groupBounds.removeAll(keepingCapacity: true)
        cursorOf.removeAll(keepingCapacity: true)
        textRuns.removeAll(keepingCapacity: true)
        cursors.removeAll(keepingCapacity: true)
        parentOf.removeAll(keepingCapacity: true)
        nodeOf.removeAll(keepingCapacity: true)
        node.removeAll(keepingCapacity: true)
        interactive.removeAll(keepingCapacity: true)
        interactiveByNode.removeAll(keepingCapacity: true)
        clearFocusOverlay(keepTarget: false)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        root.isHidden = true
        CATransaction.commit()
    }

    /// Everything off (the view is destroyed or parked).
    func reset() {
        recycledShapes.removeAll()
        for layer in layers.values { layer.removeAllAnimations() }
        content.sublayers?.forEach { $0.removeFromSuperlayer() }
        #if os(iOS) || os(tvOS)
        blended.removeFromSuperlayer(); blended.contents = nil; blendKey = nil; blends.styles = [:]
        #endif
        for pair in wrappers.values { pair.outer.removeAllAnimations() }
        layers = [:]; installed = [:]; specs = [:]; wrappers = [:]; wrapSpecs = [:]; wrapInstalled = [:]; islands = [:]; pictures = [:]; drawn = [:]; drawnSimple = [:]; shadows = [:]; hadComplexScene = false
        #if os(iOS) || os(tvOS)
        for l in live.values { l.stop() }
        live = [:]
        #endif
        node = [:]; parentOf = [:]; nodeOf = [:]; pressable = []; hoverable = []; hoverNodes = []; passes = []; groupBounds = []
        cursorOf = [:]; textRuns = [:]; cursors = []
        painted = [:]; filterShapes = [:]; sceneBox = .zero; hitExtent = nil
        interactive = []; interactiveByNode = [:]
        clearFocusOverlay(keepTarget: false)
    }

    /// The layer to place for an element: itself, or the outer of its
    /// transform pair, the element inside the inner.
    private func wrap(_ id: Int, _ layer: CALayer, _ tf: [String: Any]?, clock: Double?) -> CALayer {
        guard let tf else {
            if let pair = wrappers.removeValue(forKey: id) { pair.outer.removeFromSuperlayer() }
            wrapSpecs.removeValue(forKey: id); wrapInstalled.removeValue(forKey: id)
            return layer
        }
        let pair = wrappers[id] ?? { let p = (outer: still(CALayer()), inner: still(CALayer())); p.outer.addSublayer(p.inner); wrappers[id] = p; return p }()
        let o = nums(tf["o"])
        let origin = o.count == 2 ? CGPoint(x: o[0], y: o[1]) : .zero
        for l in [pair.outer, pair.inner] {
            l.bounds = CGRect(origin: origin, size: .zero)
            l.position = origin
        }
        pair.outer.setAffineTransform(affine(tf["i"]) ?? .identity)
        pair.inner.setAffineTransform(affine(tf["m"]) ?? .identity)
        if layer.superlayer !== pair.inner { layer.removeFromSuperlayer(); pair.inner.addSublayer(layer) }
        // The individual properties' lowered animations play on the outer
        // layer (LLP 1055.001, as a box's on iOS): each key path replaces
        // one component of its transform and keeps the others.
        let list = CssAnimation.list(tf["a"])
        wrapSpecs[id] = list.isEmpty ? nil : list
        CssAnimations.apply(list, to: pair.outer, clock: clock, installed: &wrapInstalled[id, default: [:]], offscreen: offscreen)
        return pair.outer
    }

    private func attach(_ elements: [Any], to parent: CALayer, dark: Bool, clock: Double?, alive: inout Set<Int>, seenInteractive: inout Set<UInt32>, owner: Int? = nil, hitOnly: Bool = false) {
        var order: [CALayer] = []
        for case let e as [String: Any] in elements {
            let id = Int(num(e["id"]))
            alive.insert(id)
            parentOf[id] = owner
            nodeOf[id] = UInt32(num(e["n"]))
            if e["h"] != nil { pressable.insert(id) } else { pressable.remove(id) }
            if e["hv"] != nil { hoverable.insert(id) } else { hoverable.remove(id) }
            if e["pn"] != nil { passes.insert(id) } else { passes.remove(id) }
            let text = e["tx"] as? [Any]
            let group = e["g"] != nil || text != nil
            if !hitOnly {
                recordInteractiveItem(uid: id, element: e, isText: text != nil, seen: &seenInteractive)
            }
            if !group {
                groupBounds.remove(id)
                cursorOf[id] = (e["cu"] as? String) ?? "auto"
            } else if e["gbb"] != nil {
                groupBounds.insert(id)
                cursorOf[id] = (e["cu"] as? String) ?? "auto"
            } else {
                groupBounds.remove(id)
                cursorOf.removeValue(forKey: id)
            }
            let filter = e["fl"] as? [String: Any]
            if filter == nil || hitOnly || filter.flatMap(SvgScene.dropShadow) != nil {
                filterShapes.removeValue(forKey: id)?.removeFromSuperlayer()
            }
            let layer: CALayer
            var precomputedDigest: Int?
            if let existing = layers[id], (existing is CAShapeLayer) != group { layer = existing } else {
                if let old = layers[id] {
                    node.removeValue(forKey: ObjectIdentifier(old))
                    old.removeFromSuperlayer()
                }
                if !group, !recycledShapes.isEmpty, e["fl"] == nil {
                    let digest = shapeDigest(e, dark: dark, hitOnly: hitOnly)
                    precomputedDigest = digest
                    if let hit = recycledShapes.firstIndex(where: { $0.digest == digest }) {
                        let reused = recycledShapes.remove(at: hit)
                        layer = reused.layer
                        drawn[id] = digest
                        painted[id] = reused.painted
                    } else {
                        let reused = recycledShapes.removeLast()
                        layer = reused.layer
                        drawn.removeValue(forKey: id)
                    }
                } else {
                    layer = group ? still(CALayer()) : still(CAShapeLayer())
                    drawn.removeValue(forKey: id)
                }
                layers[id] = layer
            }
            layer.opacity = Float(num(e["o"]))
            if let text {
                // @ref LLP 1055.000 D11 — text: a layer of glyph outlines per run.
                if let subs = layer.sublayers { for sub in subs { textRuns.removeValue(forKey: ObjectIdentifier(sub)) } }
                let built = SvgText.build(layer, chunks: text, dark: dark, fonts: fonts ?? SvgScene.systemFonts) { [tint] in color($0, dark: $1, tint: tint) }
                for run in built { textRuns[ObjectIdentifier(run.layer)] = (run.cursor, run.passes, run.cells) }
            } else if group {
                let vp = nums(e["vp"])
                if vp.count == 4 {
                    // A nested `svg`: its own viewport, clipped unless visible.
                    layer.anchorPoint = .zero
                    layer.bounds = CGRect(x: 0, y: 0, width: vp[2], height: vp[3])
                    layer.position = CGPoint(x: vp[0], y: vp[1])
                    layer.masksToBounds = num(e["clip"]) != 0
                    let view = affine(e["t"])
                    layer.isHidden = view == nil
                    layer.sublayerTransform = CATransform3DMakeAffineTransform(view ?? .identity)
                }
                let children = hitOnly ? filter?["c"] ?? e["c"] : e["c"]
                attach(children as? [Any] ?? [], to: layer, dark: dark, clock: clock, alive: &alive, seenInteractive: &seenInteractive, owner: id, hitOnly: hitOnly)
                // @ref LLP 1055.000 D14 — a filtered element's picture is an island.
                if !hitOnly, let fl = filter, let drop = SvgScene.dropShadow(fl) {
                    // A lone drop shadow is Core Animation's own shadow on
                    // the element, clipped to the filter region: no pixels
                    // of ours (F1's 300 shadowed POIs held a 21 MB island
                    // and 150 MB of Core Image intermediates at launch).
                    if let old = pictures.removeValue(forKey: id) { old.layer.removeFromSuperlayer(); forget(id) }
                    let pair = shadows[id] ?? { let p = (clip: still(CALayer()), cast: still(CALayer())); p.clip.addSublayer(p.cast); p.clip.anchorPoint = .zero; p.clip.masksToBounds = true; shadows[id] = p; return p }()
                    pair.clip.bounds = drop.region
                    pair.clip.position = drop.region.origin
                    pair.cast.shadowColor = drop.color
                    pair.cast.shadowOpacity = drop.opacity
                    pair.cast.shadowRadius = drop.sigma
                    pair.cast.shadowOffset = drop.offset
                    #if os(iOS) || os(tvOS)
                    // A filter isolates its source even when its shadow is transparent.
                    blends.styles[ObjectIdentifier(pair.cast)] = SvgBlend.Style(mode: 0, isolate: true)
                    #endif
                    attach(fl["c"] as? [Any] ?? [], to: pair.cast, dark: dark, clock: clock, alive: &alive, seenInteractive: &seenInteractive, owner: id)
                    if pair.clip.superlayer !== layer { layer.addSublayer(pair.clip) }
                } else if !hitOnly, let fl = filter {
                    if let pair = shadows.removeValue(forKey: id) { pair.clip.removeFromSuperlayer() }
                    var h = Hasher()
                    CssAnimations.digest(fl, into: &h)
                    #if os(iOS) || os(tvOS)
                    h.combine(synchronousFilters)
                    #endif
                    h.combine(scale); h.combine(dark)
                    let key = h.finalize()
                    let k = CGFloat(num(fl["k"])) * scale
                    let picture = pictures[id].flatMap { $0.key == key ? $0.layer : nil }
                        ?? follow(id, fl, k: k, dark: dark, clock: clock)
                        ?? SvgIsland.filter(fl, k: k, seen: seen(fl), dark: dark, fonts: fonts ?? SvgScene.systemFonts)
                    if pictures[id]?.layer !== picture { pictures[id]?.layer.removeFromSuperlayer() }
                    pictures[id] = (key, picture)
                    if picture.superlayer !== layer { layer.addSublayer(picture) }
                    let content = filterShapes[id] ?? still(CALayer())
                    content.opacity = 0
                    filterShapes[id] = content
                    attach(fl["c"] as? [Any] ?? [], to: content, dark: dark, clock: clock, alive: &alive, seenInteractive: &seenInteractive, owner: id, hitOnly: true)
                    if content.superlayer !== layer { layer.addSublayer(content) }
                } else {
                    if let old = pictures.removeValue(forKey: id) { old.layer.removeFromSuperlayer(); forget(id) }
                    if let pair = shadows.removeValue(forKey: id) { pair.clip.removeFromSuperlayer() }
                }
            } else if let shape = layer as? CAShapeLayer, (precomputedDigest != nil ? (drawn[id] != precomputedDigest ? { drawn[id] = precomputedDigest; return true }() : false) : drew(id, e, dark: dark, hitOnly: hitOnly)) {
                shape.path = path(e["p"])
                let pos = nums(e["pos"])
                shape.position = pos.count == 2 ? CGPoint(x: pos[0], y: pos[1]) : .zero
                shape.fillColor = color(e["f"], dark: dark, tint: tint)
                shape.strokeColor = color(e["s"], dark: dark, tint: tint)
                // Which paints take hits, by `pointer-events` (`hp`); a third
                // element of 1 encodes `bounding-box`. When omitted in tests,
                // fall back to the paints drawn.
                let hp = nums(e["hp"])
                if hp.count >= 3 && hp[2] != 0 {
                    if e["bb"] != nil {
                        let bb = nums(e["bb"])
                        if bb.count == 10 {
                            painted[id] = .localBoundingBox(
                                rect: CGRect(x: bb[0], y: bb[1], width: bb[2], height: bb[3]),
                                inv: CGAffineTransform(a: bb[4], b: bb[5], c: bb[6], d: bb[7], tx: bb[8], ty: bb[9])
                            )
                        } else {
                            painted[id] = .emptyBoundingBox
                        }
                    } else {
                        painted[id] = .boundingBox
                    }
                } else if hp.count == 2 {
                    painted[id] = .paints(fill: hp[0] != 0, stroke: hp[1] != 0)
                } else {
                    painted[id] = .paints(
                        fill: shape.fillColor != nil || SvgPaint.server(e["f"]) != nil,
                        stroke: shape.strokeColor != nil || SvgPaint.server(e["s"]) != nil
                    )
                }
                shape.lineWidth = CGFloat(num(e["w"]))
                shape.lineCap = Self.lineCaps[min(Int(num(e["cap"])), 2)]
                shape.lineJoin = Self.lineJoins[min(Int(num(e["join"])), 2)]
                shape.miterLimit = CGFloat(num(e["ml"]))
                shape.fillRule = num(e["rule"]) == 1 ? .evenOdd : .nonZero
                let dash = nums(e["dash"])
                shape.lineDashPattern = dash.isEmpty ? nil : dash.map { NSNumber(value: $0) }
                shape.lineDashPhase = CGFloat(num(e["ph"]))
                if !hitOnly, SvgPaint.needsParts(e) {
                    // Gradients or a paint order: part layers paint it.
                    shape.fillColor = nil; shape.strokeColor = nil
                    SvgPaint.parts(shape, e, scale: scale, dark: dark, fonts: fonts ?? SvgScene.systemFonts) { [tint] in color($0, dark: $1, tint: tint) }
                } else if shape.sublayers?.isEmpty == false {
                    shape.sublayers?.forEach { $0.removeFromSuperlayer() }
                }
            }
            if let shape = layer as? CAShapeLayer {
                // A non-scaling stroke: the path is in the content box's
                // space, and the layer undoes its parents' transforms.
                let inv = affine(e["inv"]) ?? .identity
                if shape.affineTransform() != inv { shape.setAffineTransform(inv) }
            }
            // @ref LLP 1055.000 D10 — a clip is the layer's mask; a mask
            // is an island inside it.
            let nextMask = e["cl"] != nil ? SvgPaint.clip(e["cl"]) { path($0) } : nil
            if layer.mask !== nextMask { layer.mask = nextMask }
            if !hitOnly, let mk = e["mk"] as? [String: Any] {
                var h = Hasher()
                CssAnimations.digest(mk, into: &h)
                h.combine(scale); h.combine(dark)
                let key = h.finalize()
                let m = islands[id].flatMap { $0.key == key ? $0.layer : nil }
                    ?? SvgIsland.mask(mk, k: CGFloat(num(mk["k"])) * scale, seen: seen(mk), dark: dark, fonts: fonts ?? SvgScene.systemFonts)
                islands[id] = (key, m)
                if var inner = layer.mask {
                    while let next = inner.mask { inner = next }
                    inner.mask = m
                } else {
                    layer.mask = m
                }
            } else {
                islands.removeValue(forKey: id)
            }
            node[ObjectIdentifier(layer)] = (id, UInt32(num(e["n"])))
            let list = CssAnimation.list(e["a"])
            specs[id] = list
            CssAnimations.apply(list, to: layer, clock: clock, installed: &installed[id, default: [:]], offscreen: offscreen)
            let placed = wrap(id, layer, e["tf"] as? [String: Any], clock: clock)
            #if os(macOS)
            SvgIsland.blend(placed, mode: Int(num(e["bl"])), isolate: e["iso"] != nil, scale: scale)
            #else
            let blMode = Int(num(e["bl"])), blIsolate = e["iso"] != nil
            if blMode != 0 || blIsolate {
                blends.styles[ObjectIdentifier(placed)] = SvgBlend.Style(mode: blMode, isolate: blIsolate)
            }
            #endif
            order.append(placed)
        }
        // Paint order is document order.
        if parent.sublayers?.map(ObjectIdentifier.init) != order.map(ObjectIdentifier.init) {
            for layer in order { layer.removeFromSuperlayer() }
            for layer in order { parent.addSublayer(layer) }
        }
    }
}

/// A presenter's scenes, by view id: the `svg` ops, the agent clock's
/// re-seek, and cleanup when a view goes. Box animations are the
/// animations family's (`BoxAnimations`).
final class SvgHost: SvgScenes {
    private enum StoredScene {
        case json([String: Any])
        case simple(SimpleSvgScene)
    }
    private var scenes: [UInt32: SvgScene] = [:]
    /// Each view's last scene: a `light-dark()` paint is resolved when a
    /// scene is applied, so an appearance change applies it again
    /// (minesweeper F11, paint F10).
    private var payloads: [UInt32: StoredScene] = [:]
    /// The session's fonts, for SVG text.
    private var fonts: SvgText.Fonts?
    private var seeked: Double?

    func useFonts(_ session: @escaping (CGFloat, Int, Int, Bool) -> CTFont?) {
        fonts = { size, weight, family, italic in session(size, weight, family, italic) ?? SvgScene.systemFonts(size, weight, family, italic) }
    }

    func scene(_ id: UInt32, _ payload: [String: Any], layer: CALayer?, dark: Bool, clock: Double?, limit: String?, tint: PlatformColor?) {
        guard let layer else { return }
        let scene = scenes[id] ?? { let s = SvgScene(); scenes[id] = s; return s }()
        scene.root.name = SvgLink.rootName
        if scene.root.superlayer !== layer { layer.addSublayer(scene.root) }
        scene.scale = Self.pixels(layer)
        let view = layer.delegate as? NodeView
        if let simple = payload["simple"] as? SimpleSvgScene {
            payloads[id] = .simple(simple)
            scene.applySimple(simple, dark: dark)
            if let view {
                view.hasSvgScene = true
                place(id, in: view.contentBox())
                view.overflowClipGeometryChanged()
            }
            return
        }
        scene.fonts = fonts
        scene.tint = tint
        let spec = payload["scene"] as? [String: Any] ?? [:]
        payloads[id] = .json(spec)
        scene.apply(spec, dark: dark, clock: clock)
        if let view { view.hasSvgScene = true; place(id, in: view.contentBox()) }
        scene.root.applyColorRange(limit: limit, deep: true)
        view?.overflowClipGeometryChanged()
    }

    /// Places `id`'s scene at its view's content box, which a sheet may hold:
    /// the one place a scene's root moves.
    func place(_ id: UInt32, in box: CGRect) {
        guard let root = scenes[id]?.root, root.frame != box else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        root.bounds = CGRect(origin: .zero, size: box.size)
        root.position = box.origin
        CATransaction.commit()
        scenes[id]?.placeFocusOverlay(in: box)
    }

    /// `id`'s view changed appearance: its scene is applied again in the
    /// new one. Only what the appearance reaches redraws (`drew`, and the
    /// islands' and pictures' keys, hash it); animations keep running.
    func reappear(_ id: UInt32, dark: Bool, clock: Double?, tint: PlatformColor?) {
        guard let scene = scenes[id], let stored = payloads[id] else { return }
        scene.focusOverlay.dark = dark
        switch stored {
        case .simple(let simple):
            scene.applySimple(simple, dark: dark)
        case .json(let spec):
            scene.tint = tint
            scene.apply(spec, dark: dark, clock: clock)
        }
    }

    /// Device pixels per unit of the view `layer` backs. On the Mac a page
    /// zoom magnifies the view without raising its layer's `contentsScale`,
    /// so the scale is the view's `pixelScale` (LLP 1021 §5.3.1).
    private static func pixels(_ layer: CALayer) -> CGFloat {
        #if os(macOS)
        if let scale = (layer.delegate as? NodeView)?.pixelScale { return max(1, scale) }
        #endif
        return max(1, layer.contentsScale)
    }

    /// The page zoom or the display's scale changed: each scene whose view
    /// has another scale is applied again at it, which redraws only its
    /// pixel-drawn parts (their keys hash the scale).
    func rescale(clock: Double?) {
        for (id, scene) in scenes {
            guard let layer = scene.root.superlayer, let stored = payloads[id] else { continue }
            let scale = Self.pixels(layer)
            guard scale != scene.scale else { continue }
            scene.scale = scale
            if case .json(let spec) = stored {
                scene.apply(spec, dark: (layer.delegate as? NodeView)?.drawsDark ?? false, clock: clock)
            }
        }
    }

    /// An agent moved the clock: every held animation shows the new instant.
    func seek(clock: Double?) {
        guard clock != seeked else { return }
        seeked = clock
        for scene in scenes.values { scene.seek(clock: clock) }
    }

    /// The SVG element a press at `point` (in `id`'s view) goes to, if any
    /// takes it (LLP 1055.000 D17).
    func target(_ id: UInt32, at point: CGPoint) -> UInt32? { scenes[id]?.target(at: point) }
    func pointerHit(_ id: UInt32, at point: CGPoint) -> (hover: [UInt32], cursor: String?) { scenes[id]?.pointerHit(at: point) ?? ([], nil) }
    func hasHover(_ id: UInt32) -> Bool { scenes[id]?.hasHover == true }
    func containsHover(_ id: UInt32, element: UInt32) -> Bool { scenes[id]?.containsHover(element) == true }
    func hasShapeCursor(_ id: UInt32, rootCursor: String) -> Bool { scenes[id]?.hasShapeCursor(rootCursor: rootCursor) == true }
    func hits(_ id: UInt32, at point: CGPoint) -> Bool { scenes[id]?.hits(at: point) == true }
    func paintedBounds(_ id: UInt32) -> CGRect? { scenes[id]?.paintedBounds() }
    func hitAnimationWatch(where pointFor: (UInt32) -> CGPoint?) -> HitAnimationWatch {
        var watch: HitAnimationWatch = .idle
        for (id, scene) in scenes {
            if let point = pointFor(id) {
                watch.merge(scene.hitAnimationWatch(at: point))
                if watch == .active { return .active }
            }
        }
        return watch
    }
    func hasPresentedHitAnimation(_ id: UInt32) -> Bool { scenes[id]?.hasPresentedHitAnimation() == true }
    func interactiveItems(_ id: UInt32) -> [SvgInteractiveItem] { scenes[id]?.interactive ?? [] }
    func itemBounds(_ id: UInt32, node: UInt32) -> CGRect? { scenes[id]?.itemBounds(for: node) }
    func itemFocusPath(_ id: UInt32, node: UInt32) -> CGPath? { scenes[id]?.itemFocusPath(for: node) }
    func setFocusRing(_ id: UInt32, node: UInt32?, dark: Bool, accent: CGColor?) { scenes[id]?.setFocusRing(node: node, dark: dark, accent: accent) }

    func forget(_ id: UInt32) {
        if let scene = scenes.removeValue(forKey: id) { scene.reset(); scene.root.removeFromSuperlayer() }
        payloads.removeValue(forKey: id)
    }

    func park(_ id: UInt32) -> AnyObject? {
        payloads.removeValue(forKey: id)
        guard let scene = scenes.removeValue(forKey: id) else { return nil }
        scene.park()
        return scene
    }

    func rebind(_ parked: AnyObject, as id: UInt32) {
        guard let scene = parked as? SvgScene else { return }
        scenes[id] = scene
    }

    func dropParked(_ parked: AnyObject) {
        guard let scene = parked as? SvgScene else { return }
        scene.reset()
        scene.root.removeFromSuperlayer()
    }

    func reset() {
        for scene in scenes.values { scene.reset(); scene.root.removeFromSuperlayer() }
        scenes.removeAll()
        payloads.removeAll()
        seeked = nil
    }
}
