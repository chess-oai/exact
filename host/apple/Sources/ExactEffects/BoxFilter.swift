// @ref LLP 1055.000 D14 — CSS `filter` on a box, on Apple (Filter Effects 1
// §12): the web lowers it natively; here the box's subtree is drawn as it
// would show unfiltered, the function chain runs on the GPU (the SVG
// filter engine, `SvgFilterGPU`, box effects' and also SVG groups'),
// and the result shows in a layer standing where the box stands. The box
// itself stays in the tree, masked to nothing, so it still takes hits, is
// still what the accessibility tree and the agent read, and still lays out.
// The picture is drawn again when a batch touches the box or anything in
// it, when its size, scale or appearance changes, and after an image or
// text raster under it publishes pixels; after any other batch it only
// follows the box. A box whose layer tree reads as it did at its last
// drawing (`RenderInputs`) is not drawn again: the picture follows it, and
// the chain runs over the last drawing if the chain changed. So the box's
// own motion, opacity and `filter` draw nothing of its subtree, while any
// change in the subtree, an op's or not, is drawn wherever a batch touching
// the box asks. An animation under a filtered box is sampled instead of
// lowered (`svg_lower::eligibility`, and `svg_lower::resample` when the
// filter comes after the animation).
//
// The main thread draws the subtree; the chain runs on a queue of its own,
// whose Core Image render waits for the GPU, and the old picture shows
// until the new one lands. Only a box's first picture, while it is on
// screen, is waited for, so it never shows blank. In a virtualized list of
// filtered thumbnails, every filtered box drawn after every batch, each
// waiting for the GPU, was most of a scroll's main-thread time.
//
// A lone `drop-shadow()` is none of that: it is Core Animation's own
// shadow on the box's layer, as a hand-built view casts one under an icon
// over a photo, and the render server draws it. On UIKit a lone `opacity()`
// multiplies the layer's opacity and its press and look fades instead.
import CoreGraphics
import QuartzCore
import ExactKit

final class BoxFilter: BoxFilterEffect {
    /// Stands where the box stands (its geometry mirrored), clipped by the
    /// box's `clip-path` after the filter, as CSS orders them.
    let picture = CALayer()
    /// The filtered pixels, over the region in the box's bounds space.
    private let content = CALayer()
    /// The box's mask while filtered: nothing of the box itself shows.
    let hide = CALayer()
    /// `Filter::encode` over a box of no size: its region is how far past
    /// the box the result reaches. `darkProgram`: the chain under a dark
    /// appearance, when its colours differ there (LLP 1095 D5).
    private var program: [Float] = []
    private var darkProgram: [Float]?
    /// The chain as a layer's shadow, light and dark, when it is one
    /// `drop-shadow()`; the layer casting it now.
    private var shadow: (light: FilterShadow, dark: FilterShadow)?
    private weak var caster: CALayer?
    private(set) var opacity: Float?
    private weak var faded: CALayer?
    private var baseOpacity: Float = 1
    var unfilteredOpacity: Float? { faded == nil ? nil : baseOpacity }
    /// What the picture shows: the node, its size, scale and appearance.
    private struct Drawn: Equatable { var node: UInt32, size: CGSize, scale: CGFloat, dark: Bool }
    private var drawn: Drawn?
    /// A chain running off the main thread, and the newest drawing waiting
    /// for it to finish. Each drawing is numbered; one numbered `cleared`
    /// or below is not shown.
    private struct Job { let source: CGImage, program: [Float], rect: CGRect, scale: CGSize, generation: Int }
    /// The last drawing, the chain run over it, and its layer tree's inputs
    /// as drawn (nil: unknowable, so it is drawn again whenever asked).
    private struct Kept { let job: Job; let inputs: RenderInputs? }
    private var kept: Kept?
    /// The last unfiltered drawing of the box, for tests.
    var lastDrawing: CGImage? { kept?.job.source }
    private var running = false
    private var waiting: Job?
    private var generation = 0, cleared = 0
    var drawing: Bool { running }
    /// The box casts its filter as a layer shadow: nothing to draw.
    var casts: Bool { caster != nil }
    var snapshots: Bool { opacity == nil && !casts }
    private static let allCorners: CACornerMask = [
        .layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner,
    ]
    private static let queue = DispatchQueue(label: "exact.box-filter", qos: .userInteractive)

    init() {
        for l in [picture, content, hide] {
            l.actions = ["contents": NSNull(), "bounds": NSNull(), "position": NSNull(), "transform": NSNull(),
                         "opacity": NSNull(), "hidden": NSNull(), "zPosition": NSNull(), "sublayers": NSNull(), "mask": NSNull()]
        }
        content.anchorPoint = .zero
        picture.addSublayer(content)
    }

    /// The style's `filter` (`{"p": [...], "pd": [...], "rc": [...]}`);
    /// whether a layer effect or this device's GPU can run the chain.
    func set(_ value: BatchValue?) -> Bool {
        guard case .object(let o)? = value, let p = o["p"]?.numbers, p.count > 5 else { return false }
        program = p.map(Float.init)
        darkProgram = o["pd"]?.numbers.map { $0.map(Float.init) }.flatMap { $0.count == program.count ? $0 : nil }
        #if os(iOS) || os(tvOS)
        opacity = Self.loneOpacity(p)
        if let pd = o["pd"]?.numbers, Self.loneOpacity(pd) != opacity { opacity = nil }
        #endif
        shadow = FilterShadow(program: p).flatMap { light in
            guard let pd = o["pd"]?.numbers else { return (light, light) }
            return FilterShadow(program: pd).map { (light, $0) }
        }
        return opacity != nil || shadow != nil || SvgFilterGPU.runs(program)
    }

    /// The component transfer emitted for one CSS `opacity()` by
    /// `svg::scene::box_filter`: identity RGB and the alpha table [0, factor].
    private static func loneOpacity(_ p: [Double]) -> Float? {
        let prefix: [Double] = [0, 0, 0, 0, 1, 9, -1, -3, -1e6, -1e6, 2e6, 2e6, 0, 0, 0, 0, 1, 2, 0]
        guard p.count == 20, p.dropLast().elementsEqual(prefix), let factor = p.last,
              factor.isFinite, (0...1).contains(factor) else { return nil }
        return Float(factor)
    }

    /// An engine opacity write retains its value even under `opacity(0)`.
    func presentOpacity(_ value: Float, on box: CALayer) {
        let value = min(1, max(0, value))
        guard let opacity else { unfade(); box.opacity = value; return }
        if faded !== box { unfade(); faded = box }
        baseOpacity = value
        box.opacity = value * opacity
    }

    private func unfade() {
        faded?.opacity = baseOpacity
        faded = nil
    }

    /// Stand where the box stands and, when `fresh` (what the box shows
    /// may have changed: drawn again unless its layer tree reads as it did)
    /// or its size, scale or appearance changed, draw its picture again,
    /// `scale` pixels per point. `clip`: the box's `clip-path` as a
    /// mask for the picture. `node`: the box's node, a new one in a reused
    /// view. `shown`: whether the box is on screen, where its first picture
    /// is waited for. `landed`: new filtered pixels or a layer effect showed.
    func render(_ box: CALayer, clip: CALayer?, scale: CGFloat, dark: Bool, node: UInt32, fresh: Bool = true,
                shown: Bool = true, landed: @escaping () -> Void = {}) {
        let program = dark ? darkProgram ?? self.program : self.program
        guard let parent = box.superlayer, program.count > 5 else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        let oldOpacity = box.opacity, oldMask = box.mask
        let oldShadow = (box.shadowColor, box.shadowOpacity, box.shadowRadius, box.shadowOffset)
        defer {
            if box.opacity != oldOpacity || box.mask !== oldMask || box.shadowColor != oldShadow.0
                || box.shadowOpacity != oldShadow.1 || box.shadowRadius != oldShadow.2 || box.shadowOffset != oldShadow.3 {
                landed()
            }
        }
        if opacity != nil {
            if picture.superlayer != nil { picture.removeFromSuperlayer(); clear(); drawn = nil }
            uncast()
            if box.mask !== clip { box.mask = clip }
            presentOpacity(unfilteredOpacity ?? box.opacity, on: box)
            return
        }
        unfade()
        // A layer that clips its bounds would clip its shadow, which CSS
        // draws past an `overflow: hidden` box: that box is pictured.
        if let shadow, !box.masksToBounds {
            if picture.superlayer != nil { picture.removeFromSuperlayer(); clear() }
            // The box shows, and its `clip-path` clips the shadow with it,
            // as CSS clips a filter's result.
            if picture.mask != nil { picture.mask = nil }
            if box.mask !== clip { box.mask = clip }
            if caster !== box { uncast() }
            (dark ? shadow.dark : shadow.light).cast(on: box)
            caster = box
            return
        }
        uncast()
        if box.mask !== hide { box.mask = hide }
        let b = box.bounds
        if picture.superlayer !== parent || parent.sublayers?.firstIndex(of: picture) != (parent.sublayers?.firstIndex(of: box)).map({ $0 + 1 }) {
            picture.removeFromSuperlayer()
            parent.insertSublayer(picture, above: box)
        }
        if picture.bounds != b { picture.bounds = b }
        if picture.anchorPoint != box.anchorPoint { picture.anchorPoint = box.anchorPoint }
        if picture.position != box.position { picture.position = box.position }
        if !CATransform3DEqualToTransform(picture.transform, box.transform) { picture.transform = box.transform }
        if picture.opacity != box.opacity { picture.opacity = box.opacity }
        if picture.isHidden != box.isHidden { picture.isHidden = box.isHidden }
        if picture.mask !== clip { picture.mask = clip }
        let now = Drawn(node: node, size: b.size, scale: scale, dark: dark)
        guard fresh || drawn != now else { return }
        // Out to whole device pixels: over a fraction of one the box is drawn
        // resampled and shifted by it, and a moving blur's region changes
        // every frame, so its picture would wobble (LLP 1003.002 D8).
        // Include an unclipped outer `ShadowCaster` so filters with zero
        // outset (such as `grayscale()` or `opacity()`) capture outer shadows too.
        var sourceBox = b
        let outerShadow = !box.masksToBounds ? box.sublayers?.first(where: { $0 is ShadowCaster }) as? ShadowCaster : nil
        if let outerShadow { sourceBox = sourceBox.union(outerShadow.frame) }
        let (left, top) = (floor((sourceBox.minX + CGFloat(program[0])) * scale), floor((sourceBox.minY + CGFloat(program[1])) * scale))
        let right = ceil((sourceBox.maxX + CGFloat(program[0]) + CGFloat(program[2])) * scale)
        let bottom = ceil((sourceBox.maxY + CGFloat(program[1]) + CGFloat(program[3])) * scale)
        let region = CGRect(x: left / scale, y: top / scale, width: (right - left) / scale, height: (bottom - top) / scale)
        let extent = FilterExtent.extent(region, k: scale, seen: nil, limit: FilterExtent.budget / 24)
        // The tree reads as drawn, over the same region: the drawing stands.
        if drawn == now, let kept, let (rect, _, _, _) = extent, rect == kept.job.rect, let was = kept.inputs, RenderInputs(box) == was {
            guard program != kept.job.program else { return }
            generation += 1
            let job = Job(source: kept.job.source, program: program, rect: rect, scale: kept.job.scale, generation: generation)
            self.kept = Kept(job: job, inputs: was)
            run(job, landed: landed)
            return
        }
        // Another node's picture (a reused view) is not this one's to show
        // while this one's is drawn.
        let first = drawn?.node != node
        if first { clear() }
        drawn = now
        guard let (rect, w, h, _) = extent,
              let space = CGColorSpace(name: CGColorSpace.sRGB),
              let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: space,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else {
            clear()
            return
        }
        // Top row first, points to pixels, the region's corner at zero.
        ctx.translateBy(x: 0, y: CGFloat(h))
        ctx.scaleBy(x: 1, y: -1)
        ctx.scaleBy(x: CGFloat(w) / rect.width, y: CGFloat(h) / rect.height)
        ctx.translateBy(x: -rect.minX, y: -rect.minY)
        // The box as it shows unfiltered: without the mask that hides it
        // (or its clip, which the picture takes), at its own opacity (the
        // picture's). `CALayer.render(in:)` rounds every corner of a layer's
        // `cornerRadius` and ignores `maskedCorners`, so where the picture
        // carries the outline mask, clear a partial radius for the draw.
        box.displayIfNeeded()
        let (mask, opacity, cornerRadius) = (box.mask, box.opacity, box.cornerRadius)
        let clearPartialRadius = clip != nil && box.masksToBounds && cornerRadius > 0 && box.maskedCorners != Self.allCorners
        var clearedSublayers: [(CALayer, CGFloat)] = []
        if clearPartialRadius {
            box.cornerRadius = 0
            for sub in box.sublayers ?? [] where sub.delegate == nil && sub.cornerRadius > 0
                && sub.maskedCorners == box.maskedCorners && sub.bounds == box.bounds {
                clearedSublayers.append((sub, sub.cornerRadius))
                sub.cornerRadius = 0
            }
        }
        box.mask = nil
        box.opacity = 1
        outerShadow?.drawShadows(in: ctx, scale: CGFloat(w) / rect.width)
        box.render(in: ctx)
        if clearPartialRadius {
            box.cornerRadius = cornerRadius
            for (sub, radius) in clearedSublayers { sub.cornerRadius = radius }
        }
        box.mask = mask
        box.opacity = opacity
        guard let source = ctx.makeImage() else { clear(); return }
        generation += 1
        let job = Job(source: source, program: program, rect: rect,
                      scale: CGSize(width: CGFloat(w) / rect.width, height: CGFloat(h) / rect.height), generation: generation)
        kept = Kept(job: job, inputs: RenderInputs(box))
        if first && shown {
            show(Self.run(job), in: rect)
        } else {
            run(job, landed: landed)
        }
    }

    private static func run(_ job: Job) -> CGImage? {
        SvgFilterGPU.run(job.program, source: job.source, origin: job.rect.origin, scale: job.scale)
    }

    /// The chain on the queue, one job at a time, the newest waiting.
    private func run(_ job: Job, landed: @escaping () -> Void) {
        guard !running else { waiting = job; return }
        running = true
        Self.queue.async { [weak self] in
            let out = Self.run(job)
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                running = false
                if job.generation > cleared {
                    CATransaction.begin()
                    CATransaction.setDisableActions(true)
                    show(out, in: job.rect)
                    CATransaction.commit()
                    landed()
                }
                if let next = waiting {
                    waiting = nil
                    run(next, landed: landed)
                }
            }
        }
    }

    private func show(_ image: CGImage?, in rect: CGRect) {
        guard let image else { content.contents = nil; return }
        content.frame = rect
        content.contents = image
    }

    /// No picture, and none on its way.
    private func clear() {
        content.contents = nil
        kept = nil
        cleared = generation
        waiting = nil
    }

    /// The box is no longer filtered.
    func remove() {
        picture.removeFromSuperlayer()
        clear()
        drawn = nil
        uncast()
        unfade()
    }

    private func uncast() {
        caster.map(FilterShadow.uncast)
        caster = nil
    }
}

/// A lone `drop-shadow()` as Core Animation casts it: the alpha of the
/// layer and everything in it, blurred with `shadowRadius` as the
/// Gaussian's σ (the function's third length, as Filter Effects 1 defines
/// `drop-shadow()`).
struct FilterShadow {
    let color: CGColor
    let opacity: Float
    let radius: CGFloat
    let offset: CGSize

    init?(program: [Double]) {
        guard let drop = FilterProgram.dropShadow(program: program) else { return nil }
        (color, opacity, radius, offset) = (drop.color, drop.opacity, drop.sigma, drop.offset)
    }

    func cast(on layer: CALayer) {
        if layer.shadowColor != color { layer.shadowColor = color }
        if layer.shadowOpacity != opacity { layer.shadowOpacity = opacity }
        if layer.shadowRadius != radius { layer.shadowRadius = radius }
        if layer.shadowOffset != offset { layer.shadowOffset = offset }
    }

    static func uncast(_ layer: CALayer) {
        layer.shadowOpacity = 0
    }
}

/// A presenter's filtered boxes, and which of them to draw again: those a
/// batch touched (the box or anything in it), and those under which pixels
/// were published between batches.
final class BoxFilters: BoxFilterSet {
    private struct Entry {
        weak var view: NodeView?
        /// Draw the picture again (`true`), or follow the box and draw only
        /// if its size, scale or appearance changed.
        var render: (_ fresh: Bool) -> Void
        var depth: Int {
            var n = 0, parent = view?.superview
            while let v = parent { n += 1; parent = v.superview }
            return n
        }
    }
    private var views: [ObjectIdentifier: Entry] = [:]
    private var pending: Set<ObjectIdentifier> = []
    private var queued = false
    /// Whether any box is pictured, as the last batch left them: a screen
    /// whose filters are all layer effects walks up from no touched node.
    private var pictured = false

    func add(_ view: NodeView, render: @escaping (_ fresh: Bool) -> Void) {
        views[ObjectIdentifier(view)] = Entry(view: view, render: render)
        pictured = true
    }
    func remove(_ view: NodeView) { let key = ObjectIdentifier(view); views.removeValue(forKey: key); pending.remove(key) }
    var isEmpty: Bool { views.isEmpty }
    /// A picture is on its way or waits to be drawn.
    var drawing: Bool { queued || views.values.contains { $0.view?.boxFilter?.drawing == true } }

    /// A batch changed `view`: it and every filtered box above it draw
    /// again as the batch ends.
    func touched(_ view: PlatformView) {
        guard pictured else { return }
        var at: PlatformView? = view
        while let v = at {
            let key = ObjectIdentifier(v)
            if views[key] != nil { pending.insert(key) }
            at = v.superview
        }
    }

    /// `view` published pixels between batches: it and every filtered box
    /// above it draw again.
    func changed(_ view: PlatformView) {
        touched(view)
        schedule()
    }

    func filtered(above view: PlatformView) -> Bool {
        views.values.contains { entry in
            guard let box = entry.view, box !== view else { return false }
            return view.isDescendant(of: box)
        }
    }

    /// `view`'s filtered output changed: the filtered boxes above it draw again.
    func landed(_ view: NodeView) {
        guard let parent = view.superview else { return }
        changed(parent)
    }

    private func schedule() {
        guard !pending.isEmpty, !queued else { return }
        queued = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            queued = false
            let entries = pending.compactMap { self.views[$0] }
            pending.removeAll(keepingCapacity: true)
            draw(entries)
        }
    }

    /// Inner pictures must land before their filtered ancestors copy them.
    private func draw(_ entries: [Entry]) {
        for entry in entries.sorted(by: { $0.depth > $1.depth }) where entry.view != nil { entry.render(true) }
    }

    /// As a batch ends: what it touched draws again; every other box
    /// follows its own.
    func render() {
        let fresh = pending.compactMap { views[$0] }
        for (key, entry) in views where !pending.contains(key) { entry.render(false) }
        pending.removeAll(keepingCapacity: true)
        draw(fresh)
        pictured = views.values.contains { $0.view?.boxFilter?.snapshots == true }
    }

    func reset() {
        views.removeAll()
        pending.removeAll()
        pictured = false
    }
}
