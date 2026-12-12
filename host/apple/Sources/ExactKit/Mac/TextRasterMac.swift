// Paragraph text rasterized off the main thread. @ref LLP 1044 F4, LLP 1008 §3
//
// AppKit paints a layer-backed view only where it is visible, so a paragraph
// scrolling into view is painted in strips: a backing buffer, a display-list
// replay and a texture upload per paragraph per frame, on the main thread, in
// the frame that has to move — half of what that thread did during a scroll.
// Here a paragraph's text is drawn once, whole, on a worker, into a surface the
// view's layer shows. The main thread mounts the row; the pixels arrive behind it,
// while the row is still a screen away. Scrolling mounted text is compositing.
//
// `NodeView.draw` still paints text for everything this declines: a
// selection, direct offscreen drawing, a decorated text box, a paragraph
// taller than a screen, and one too small to repay a surface (unless HDR).
#if os(macOS)
import AppKit
import CoreText
import ExactCore
import IOSurface

/// Cached local ink extent used to bound `NSView.visibleRect` for plain single-line
/// drawn labels so AppKit does not invalidate their backing store on origin moves.
enum LabelInkBounds {
    case uncomputed
    case full
    case bounded(rect: CGRect, scale: CGFloat, namespace: Int, clipped: Bool)
}

extension BatchOp {
    /// Placement and stacking carry the backing store. Frame and style setters
    /// invalidate it when the new geometry or resolved paint requires it.
    var paintsMacText: Bool {
        switch op {
        case .rank, .frame, .style: return false
        case .present: return !["translate", "rotate", "scale", "layout", "opacity"].contains(property)
        default: return true
        }
    }
}

final class TextRasterizer {
    /// Points — about a screenful. A taller paragraph is never seen whole, and a
    /// bitmap is all or nothing: a 245-line code block was one 33 MB surface,
    /// more than every other text pixel in the document together. AppKit's
    /// strips back only what is on screen.
    static let maxHeight: CGFloat = 1024
    /// Pixels. A surface has a fixed cost — an IOSurface, and its registration
    /// with the render server when a layer first shows it — that a few glyphs
    /// never repay: a table of 32 narrow cells made one per cell as each row
    /// mounted and scrolled at 31–35 fps, where AppKit drawing the cells into
    /// their layers' own backing stores made 51–58. Smaller text draws.
    static let minPixels: CGFloat = 16384
    /// Pixels, for text in a kept list row (`NodeView.inKeptRow`): a row its
    /// windowed list has rebound to another item. Such a row stays built as
    /// it scrolls in and out, so a surface is made once and shown at every
    /// pass, where drawn text is drawn again on the main thread whenever
    /// AppKit redisplays it:
    /// a library grid's 556 card labels (125×32 and 125×20 points, just under
    /// `minPixels` at 2×) were 1,500 CPU draws in a 30-fling scroll and most
    /// of each frame's Core Animation commit (4.7 ms p50), against 37 draws
    /// and 1.7 ms with them rasterized.
    static let minPixelsInList: CGFloat = 4096
    // Keep italic overhang and ink outside tight line boxes, but never size
    // a surface to an unbreakable line's potentially unbounded advance.
    static let maxInkOverflow = TextRasterJob.maxInkOverflow

    // A slice limits admission rate, not outstanding work. Keep no backlog:
    // the next pump tries the still-nearby paragraphs again when a worker is
    // free, so navigation and resize cannot queue obsolete document pixels.
    private var active = 0
    private static let maxConcurrent = 2
    /// A freed slot resumes admission even when its pixels were discarded.
    var slotFreed: (() -> Void)?

    /// Completed surfaces are immutable and may back several layers. Keep only
    /// small paragraphs, charging their IOSurface allocations and key text.
    /// Ordinary rasters start at 64 KiB of pixels; 256 KiB leaves room for labels
    /// and allocation alignment without retaining whole document paragraphs.
    private struct Kept {
        let image: TextRasterImage
        let bytes: Int
        var used: UInt64
    }
    private var kept: [TextRasterKey: Kept] = [:]
    private var keptBytes = 0
    private var keptClock: UInt64 = 0
    /// The `TextEngine.namespace` the kept surfaces were painted in.
    private var keptNamespace: Int?
    private static let keptLimit = 4 * 1024 * 1024
    private static let keptEntryLimit = 256 * 1024

    private func keptImage(_ key: TextRasterKey, namespace: Int) -> TextRasterImage? {
        if keptNamespace != namespace {
            kept.removeAll(); keptBytes = 0
            keptNamespace = namespace
        }
        guard var hit = kept[key] else { return nil }
        keptClock += 1
        hit.used = keptClock; kept[key] = hit
        return hit.image
    }

    private func keep(_ image: TextRasterImage?, for key: TextRasterKey, namespace: Int) -> TextRasterImage? {
        // A late worker cannot repopulate an obsolete engine, font catalog or line scale.
        guard let image, namespace == keptNamespace else { return image }
        if let shared = keptImage(key, namespace: namespace) { return shared }
        let text = key.spec.runs.reduce(0) { $0 + $1.text.utf8.count }
        let bytes = image.surface.allocationSize + (image.cast?.allocationSize ?? 0) + text
        guard bytes <= Self.keptEntryLimit else { return image }
        keptClock += 1
        kept[key] = Kept(image: image, bytes: bytes, used: keptClock)
        keptBytes += bytes
        if keptBytes > Self.keptLimit {
            for (key, entry) in kept.sorted(by: { $0.value.used < $1.value.used }) {
                kept.removeValue(forKey: key); keptBytes -= entry.bytes
                if keptBytes <= Self.keptLimit * 3 / 4 { break }
            }
        }
        assert(keptBytes >= 0)
        return image
    }

    private func begin(_ node: NodeView, key: TextRasterKey, namespace: Int) {
        node.textRasterKey = key
        node.textRasterNamespace = namespace
        node.textRasterReady = false
        node.textRasterFailed = false
        node.textRasterPending = false
    }

    private func reuse(_ node: NodeView, key: TextRasterKey, deferOffscreen: Bool = false) -> Bool {
        guard let namespace = node.text?.namespace, let image = keptImage(key, namespace: namespace) else { return false }
        begin(node, key: key, namespace: namespace)
        node.showTextRaster(image.surface, for: key, frame: image.frame, cast: image.cast, deferOffscreen: deferOffscreen)
        return true
    }

    private func key(_ node: NodeView) -> TextRasterKey {
        TextRasterKey(spec: node.paragraphSpec(), size: node.bounds.size,
                      box: node.paragraphBox(), scale: node.pixelScale ?? 2)
    }

    private func prepare(_ node: NodeView, key: TextRasterKey) -> TextRasterJob? {
        guard let engine = node.text else { return nil }
        let layout = engine.measuredLayout(key.spec, width: key.box.width, wantGlyphs: key.spec.color.count == 4)
        let paragraph = layout.lines == nil ? node.paragraphLayout() : nil
        guard let geometry = layout.lines ?? paragraph.map(LineGeometry.init) else { return nil }
        begin(node, key: key, namespace: engine.namespace)
        let source = paragraph?.shape?.attributed ?? engine.attributed(key.spec)
        return TextRasterJob(source: source.copy() as! NSAttributedString,
                   ranges: geometry.ranges, baselines: geometry.baselines,
                   flush: key.spec.align == 1 ? 0.5 : key.spec.align == 2 ? 1 : 0, whiteSpace: key.spec.whiteSpace, justifies: key.spec.align == 3, insets: paragraph?.insets ?? LineInsets(key.spec, source: source),
                   box: key.box, size: key.size, scale: key.scale, lineScale: engine.lineScale, ellipsis: key.spec.ellipsis, clamped: geometry.clamped,
                   shadow: key.spec.hdrShadow.map(TextRunShadow.init), antialiased: key.spec.antialiased,
                   measuredGlyphs: layout.glyphs,
                   measuredColor: TextEngine.color(key.spec.color).cgColor)
    }

    /// Only first pixels may rasterize synchronously. A replacement uses the
    /// visible batch below, or a worker if an AppKit display pass gets here first.
    @discardableResult
    func ensure(_ node: NodeView, urgent: Bool) -> Bool {
        if node.textRasterFailed, node.textRasterKey != nil, node.textRasterNamespaceCurrent { return true }
        guard node.rastersText else { return true }
        let key = key(node)
        if node.textRasterKey == key, node.textRasterNamespaceCurrent, node.textRasterReady || !urgent || node.textRaster != nil {
            if node.textRasterReady && node.textRasterPending { node.presentTextRaster() }
            return true
        }
        if reuse(node, key: key, deferOffscreen: !urgent) { return true }
        guard let engine = node.text else { node.dropTextRaster(); return true }
        let namespace = engine.namespace
        let firstPixels = urgent && node.textRaster == nil && !node.textRasterUsesStrips
        guard firstPixels || active < Self.maxConcurrent else { return false }
        guard let job = prepare(node, key: key) else { node.dropTextRaster(); return true }
        if firstPixels {
            let lines = job.measuredGlyphs == nil ? node.text?.rasterLines(key.spec, ranges: job.ranges, width: key.box.width).1 : nil
            let image = keep(Self.render(job, firstPixels: true, lines: lines), for: key, namespace: namespace)
            node.showTextRaster(image?.surface, for: key, frame: image?.frame, cast: image?.cast)
            return true
        }
        if urgent { node.useTextStrips() }
        active += 1
        RegionTextExecutor.queue.addOperation { [weak self, weak node, weak engine] in
            let image = Self.render(job)
            DispatchQueue.main.async { [weak self, weak node, weak engine] in
                if let self {
                    assert(self.active > 0)
                    self.active -= 1
                }
                if let self, let engine, engine.namespace == namespace, node == nil || node?.text === engine {
                    let image = self.keep(image, for: key, namespace: namespace)
                    node?.showTextRaster(image?.surface, for: key, frame: image?.frame, cast: image?.cast, deferOffscreen: true)
                } else if let node, node.textRasterKey == key, node.textRasterNamespace == namespace, !node.textRasterReady {
                    // Still the node's job, in a namespace no longer its engine's: ask again.
                    node.invalidateText()
                }
                self?.slotFreed?()
            }
        }
        return true
    }

    // One visible replacement set at a time, on the existing raster workers.
    // The main thread reads results only after both workers leave the group.
    private final class Replacement {
        let group = DispatchGroup()
        let lock = NSLock()
        var images: [Int: TextRasterImage] = [:]
        var published = false
        func put(_ image: TextRasterImage?, at index: Int) {
            lock.lock(); defer { lock.unlock() }
            images[index] = image
        }
    }
    private var replacing = false

    private struct Paint {
        let node: NodeView
        let key: TextRasterKey
        let job: TextRasterJob
        let engine: TextEngine
        let namespace: Int
    }

    /// New geometry and its pixels become visible in one transaction. Spend
    /// at most a quarter frame waiting; on timeout AppKit draws the new-width
    /// visible strips in this display pass. No stale line breaks cross a frame.
    /// A live resize skips full rasters when at least half their pixels are hidden.
    @discardableResult
    func replaceVisible(_ nodes: [NodeView], wait: TimeInterval) -> Bool {
        var jobs: [Paint] = []
        var deferred = false
        // Only a paragraph that has pixels to replace, asked first: most near the port are drawn by AppKit, and
        // `canRasterText` is the costly question.
        for node in nodes where (node.textRaster != nil || node.textRasterUsesStrips) && node.needsTextRaster && node.canRasterText {
            let key = key(node)
            if node.textRasterKey == key, node.textRasterNamespaceCurrent {
                if node.textRasterReady && node.textRasterPending { node.presentTextRaster() }
                continue
            }
            let visible = node.presenter?.textIsVisible(node) == true
            guard visible else { continue }
            if reuse(node, key: key) { continue }
            let port = node.presenter?.textScrollportRect(node) ?? node.visibleRect
            if replacing || active > 0 || (node.inLiveResize && port.height < node.bounds.height * 0.5) {
                node.useTextStrips()
                // Busy workers request the next pass when they finish.
                // Occluded live-resize text still needs a later frame.
                deferred = deferred || active == 0
                continue
            }
            if let engine = node.text, let job = prepare(node, key: key) {
                jobs.append(Paint(node: node, key: key, job: job, engine: engine, namespace: engine.namespace))
            }
        }
        guard !jobs.isEmpty else { return deferred }
        replacing = true
        let result = Replacement()
        let work = jobs
        let workers = min(Self.maxConcurrent, jobs.count)
        active += workers
        // Two bounded lanes, no job per paragraph queued behind old widths.
        for lane in 0..<workers {
            result.group.enter()
            RegionTextExecutor.queue.addOperation {
                for index in stride(from: lane, to: work.count, by: workers) {
                    result.put(Self.render(work[index].job), at: index)
                }
                result.group.leave()
            }
        }
        let publish = { [weak self] in
            guard !result.published else { return }
            result.published = true
            if let self {
                assert(self.active >= workers)
                self.active -= workers
                self.replacing = false
            }
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            for (index, entry) in jobs.enumerated() {
                guard entry.node.text === entry.engine, entry.engine.namespace == entry.namespace else {
                    if entry.node.textRasterKey == entry.key, entry.node.textRasterNamespace == entry.namespace,
                       !entry.node.textRasterReady { entry.node.invalidateText() }
                    continue
                }
                let image = self?.keep(result.images[index], for: entry.key, namespace: entry.namespace)
                entry.node.showTextRaster(image?.surface, for: entry.key, frame: image?.frame, cast: image?.cast)
            }
            CATransaction.commit()
            self?.slotFreed?()
        }
        if result.group.wait(timeout: .now() + max(0, wait)) == .success {
            publish()
        } else {
            for entry in jobs { entry.node.useTextStrips() }
            result.group.notify(queue: .main, execute: publish)
        }
        return deferred
    }

    /// The same paint `TextEngine.draw` makes — a y-down context, one
    /// `CTLineDraw` per line, baselines rounded to points — into an sRGB
    /// IOSurface. A surface is what the render server composites: a CGImage
    /// would be converted and copied for it on the main thread, at commit.
    /// Workers create their own lines from source and ranges.
    private static func render(_ job: TextRasterJob, firstPixels: Bool = false, lines: [CTLine]? = nil) -> TextRasterImage? {
        assert(!Thread.isMainThread || firstPixels, "replacement rasterization belongs to workers")
        return job.render(lines: lines)
    }
}

extension NodeView {
    private static let placementStyleKeys: Set<String> = ["left", "top", "right", "bottom", "z_index", "transform_origin"]

    func applyBatchStyle(_ incoming: NodeStyle) {
        let next = presented(incoming)
        if isParagraph, onlyPlacementChanged(to: next) {
            guard next != style else { return }
            let originChanged = next["transform_origin"] != style["transform_origin"]
            style = next
            if originChanged { applyTransform() }
            return
        }
        if kind == "text" { presenter?.touched(id, textChanged: true) }
        applyStyle(next)
    }

    /// Placement rows that the presenter applies through frame, rank and transform ops,
    /// without altering a paragraph's painted text or box. Fixed gradients, filters,
    /// backdrops and materials depend on viewport geometry, so `transform_origin` edits
    /// on them take the full style path.
    private func onlyPlacementChanged(to next: NodeStyle) -> Bool {
        if next == style { return true }
        if next["transform_origin"] != style["transform_origin"],
           gradientFixed || hasBoxFilter || !backdropOperations.isEmpty || materialView != nil {
            return false
        }
        func sameWritten(_ a: BatchValue?, _ b: BatchValue?) -> Bool {
            if a == b { return true }
            let la = a?.array?.filter { !Self.placementStyleKeys.contains($0.string ?? "") } ?? []
            let lb = b?.array?.filter { !Self.placementStyleKeys.contains($0.string ?? "") } ?? []
            return la == lb
        }
        for (k, v) in style {
            if Self.placementStyleKeys.contains(k) { continue }
            if k == "written" {
                if !sameWritten(v, next[k]) { return false }
            } else if next[k] != v {
                return false
            }
        }
        for (k, v) in next where style[k] == nil {
            if Self.placementStyleKeys.contains(k) { continue }
            if k == "written" {
                if !sameWritten(nil, v) { return false }
            } else {
                return false
            }
        }
        return true
    }

    private var hasActiveTextSelection: Bool {
        guard let selection = presenter?.selection, selection.isActive,
              let range = selection.range(self) else { return false }
        return range.length > 0
    }

    private func resolvedLabelScale(for gridScale: CGFloat = 0) -> CGFloat {
        if let scale = pixelScale, scale > 0 { return scale }
        if gridScale > 0 { return gridScale }
        return presenter?.gridScale ?? 1
    }

    /// Plain single-line labels whose drawn pixels lie inside `bounds.union(ink)`.
    /// Shadows, filters, focus rings, active selections, fixed gradients and
    /// `background-clip: text` stay on AppKit's full backing.
    private var eligibleForBoundedLabelInk: Bool {
        isParagraph && window != nil && bounds.width > 0 && bounds.height > 0
            && !rastersText && readerParagraph == nil
            && !focusVisible && !bareFieldFocused && !pressPaint.focusShown && !showsFocusRingLayer
            && !hasActiveTextSelection && !hasBoxFilter && style["filter"] == nil
            && shadowCaster == nil && insetCaster == nil && shadowStand == nil && style["box_shadow"] == nil
            && backdropOperations.isEmpty && materialView == nil && frameHolder == nil && !hasFrameOutset
            && !gradientFixed && backgroundClip == "border-box"
            && proseMarker == nil && subviews.isEmpty
            && flowShapes.isEmpty && columnRecord == nil
            && presenter?.session?.regions.owns(self) != true
    }

    @discardableResult
    func cacheDirectLabelInk(_ paragraph: Paragraph, spec: Spec, scale: CGFloat) -> CGRect? {
        guard let namespace = text?.namespace,
              let rect = directLabelInk(paragraph, spec: spec, scale: scale) else {
            labelInk = .full
            return nil
        }
        let covered = bounds.union(rect)
        labelInk = .bounded(rect: rect, scale: scale, namespace: namespace,
                            clipped: super.visibleRect.intersection(covered) != covered)
        return rect
    }

    func noteLabelDrawn(_ paragraph: Paragraph, spec: Spec, scale: CGFloat) {
        guard !Capture.capturing else { return }
        switch labelInk {
        case .uncomputed:
            _ = cacheDirectLabelInk(paragraph, spec: spec, scale: scale)
        case .bounded(let rect, let cachedScale, let namespace, _):
            let covered = bounds.union(rect)
            labelInk = .bounded(rect: rect, scale: cachedScale, namespace: namespace,
                                clipped: super.visibleRect.intersection(covered) != covered)
        case .full:
            break
        }
    }

    package override var visibleRect: NSRect {
        let raw = super.visibleRect
        guard case .bounded(let rect, let cachedScale, let namespace, _) = labelInk,
              !raw.isEmpty, !Capture.capturing,
              cachedScale == resolvedLabelScale(), namespace == text?.namespace,
              eligibleForBoundedLabelInk else {
            return raw
        }
        return raw.intersection(bounds.union(rect))
    }

    /// Checks whether moving a paragraph to `place` can keep its existing backing store.
    /// Returns the pre-move clipped backing rect when bounded, so `finishLabelMove` can
    /// force a clean redraw if the move changed viewport-edge clipping.
    func prepareLabelMove(to place: GridPlace) -> CGRect? {
        guard let old = grid, old != place else { return nil }
        guard old.layout.size == place.layout.size,
              old.drawn.size == place.drawn.size,
              old.origin.scale == place.origin.scale,
              !gradientFixed,
              !hasActiveTextSelection else {
            labelInk = .uncomputed
            needsDisplay = true
            return nil
        }
        let scale = resolvedLabelScale(for: place.origin.scale)
        if case .uncomputed = labelInk, textLayoutValid,
           let paragraph = cachedTextLayout?.paragraph, let spec = cachedTextSpec {
            _ = cacheDirectLabelInk(paragraph, spec: spec, scale: scale)
        }
        if old.baselineDrop != place.baselineDrop {
            if case .bounded(_, let cachedScale, let namespace, _) = labelInk,
               cachedScale == scale, namespace == text?.namespace,
               let paragraph = cachedTextLayout?.paragraph,
               let baseline = paragraph.baselines.first {
                let top = paragraphBox().minY
                let next = top + place.baselineDrop - old.baselineDrop
                if TextEngine.paintedLine(baseline, top: top, scale: scale, lineScale: paragraph.lineScale)
                    != TextEngine.paintedLine(baseline, top: next, scale: scale, lineScale: paragraph.lineScale) {
                    labelInk = .uncomputed
                    needsDisplay = true
                    return nil
                }
            } else {
                labelInk = .uncomputed
                needsDisplay = true
                return nil
            }
        }
        guard case .bounded(let rect, let cachedScale, let namespace, _) = labelInk,
              cachedScale == scale, namespace == text?.namespace,
              eligibleForBoundedLabelInk else { return nil }
        return super.visibleRect.intersection(bounds.union(rect))
    }

    func finishLabelMove(previousClip: CGRect) {
        guard case .bounded(let rect, let cachedScale, let namespace, _) = labelInk,
              cachedScale == resolvedLabelScale(), namespace == text?.namespace,
              eligibleForBoundedLabelInk else { return }
        let covered = bounds.union(rect)
        let currentClip = super.visibleRect.intersection(covered)
        if currentClip.isEmpty {
            labelInk = .bounded(rect: rect, scale: cachedScale, namespace: namespace, clipped: true)
        } else if currentClip != previousClip {
            needsDisplay = true
        }
    }

    /// Re-display a bounded label whose ancestor moved it into, within, or out of a viewport clip.
    func labelMovedByAncestor() {
        guard case .bounded(let rect, let cachedScale, let namespace, let wasClipped) = labelInk,
              cachedScale == resolvedLabelScale(), namespace == text?.namespace,
              eligibleForBoundedLabelInk else { return }
        let covered = bounds.union(rect)
        let currentClip = super.visibleRect.intersection(covered)
        let nowClipped = currentClip != covered
        if currentClip.isEmpty {
            if !wasClipped {
                labelInk = .bounded(rect: rect, scale: cachedScale, namespace: namespace, clipped: true)
            }
        } else if wasClipped || nowClipped {
            needsDisplay = true
        }
    }

    /// AppKit backs an unclipped view out to its visible rectangle, which can
    /// reach the far side of the window. For a single line of plain glyphs,
    /// Core Text gives us its ink, including overhang outside the layout box.
    /// Other paint keeps AppKit's full coverage.
    func directLabelInk(_ paragraph: Paragraph, spec: Spec, scale: CGFloat) -> CGRect? {
        guard eligibleForBoundedLabelInk,
              paragraph.lines.count == 1, let line = paragraph.lines.first, let baseline = paragraph.baselines.first,
              spec.runs.count == 1, let run = spec.runs.first,
              spec.shadow == nil, spec.hdrShadow == nil, run.shadow == nil, run.stroke == nil,
              run.decoration.isEmpty, run.decorationSpec.isDefault, !run.underlined,
              run.atomIcon == nil, run.box == nil, run.background == nil,
              run.border == nil, run.outerBackgrounds.isEmpty else { return nil }
        let box = paragraphBox(), drawn = spec.ellipsis ? paragraph.ellipsized(0, spec: spec, width: box.width) : line
        let ink = CTLineGetImageBounds(drawn, nil).union(CTLineGetBoundsWithOptions(drawn, .useGlyphPathBounds))
        var ascent: CGFloat = 0, descent: CGFloat = 0
        let width = CGFloat(CTLineGetTypographicBounds(drawn, &ascent, &descent, nil))
        let extent = CGRect(x: 0, y: -descent, width: width, height: ascent + descent).union(ink)
        let x = box.minX + paragraph.origin(0, align: spec.align, width: box.width)
        let y = TextEngine.paintedLine(baseline, top: box.minY, scale: scale, lineScale: paragraph.lineScale)
        // Two points of slack cover Core Graphics font smoothing and italic overhang beyond path bounds.
        return CGRect(x: x + extent.minX, y: y - extent.maxY, width: extent.width, height: extent.height)
            .insetBy(dx: -2, dy: -2).integral
    }

    /// Whether this paragraph's text is a rasterized surface rather than
    /// something `draw` paints. Asked by AppKit through `wantsUpdateLayer`.
    var rastersText: Bool { canRasterText && !textRasterUsesStrips }

    var canRasterText: Bool {
        if textRasterFailed, textRasterKey != nil, textRasterNamespaceCurrent { return false }
        // Cheapest first: this is asked of every visible paragraph on every
        // text refresh, and the ancestor walk and the paragraph's spec are
        // the costly questions.
        // `text-overflow: ellipsis` truncates in the raster job, as `draw(_:)`
        // does, and a `line-clamp`'s last line is made again from the range
        // it broke at (`LineGeometry.clamped`), as on iOS (873cec46e): a
        // clamped or ellipsized label no longer paints on the main thread.
        guard kind == "text", isParagraph, flowShapes.isEmpty, columnRecord == nil, !hasBoxPaint, !Capture.capturing, !hasBackgroundClipText,
              bounds.width > 0, bounds.height > 0, bounds.height <= TextRasterizer.maxHeight,
              window != nil, readerParagraph == nil, let presenter else { return false }
        // Canvas snapshots must share our surfaces, not AppKit's backing
        // stores: borrowing those can blank the live label after scrolling.
        guard !textIsSmall || canvasAbove != nil else { return false }
        if presenter.selection.isActive, let selected = presenter.selection.range(self), selected.length > 0 { return false }
        if presenter.session?.regions.owns(self) == true { return false }
        return !paintsVisibleInlineRun
    }

    /// Bumped by every mount (`prepareToMount(under:)`), removal and first
    /// renewal: an `inKeptRow` from an earlier epoch is stale.
    nonisolated(unsafe) static var mountEpoch: UInt64 = 0

    /// Whether this node is in a row its windowed list (`ListHosting.owns`)
    /// has rebound to another item (LLP 1078), where its text rasterizes
    /// from `TextRasterizer.minPixelsInList`. Other text keeps `minPixels`:
    /// rows built anew (a row the runner never rebinds, as one holding a
    /// text input; every row while VoiceOver or Switch Control turns reuse
    /// off; a row not yet rebound), which a fling builds as it passes them,
    /// a surface per label on the main thread; an eager list's, which keeps
    /// every label it showed; and a native table's (`TableRowCell` mounts
    /// its row under no parent), the narrow-cell case `minPixels` was
    /// measured on. The answer follows the parents each node was mounted
    /// under to the first list, and holds until the next epoch.
    var inKeptRow: Bool {
        guard presenter?.hasRenewedLists == true else { return false }
        if let kept = keptRowCache, kept.epoch == NodeView.mountEpoch { return kept.kept }
        var kept = false, node = self, fast: NodeView? = mountParent
        // A stale parent can name a descendant: Floyd's cycle guard ends without heap allocation.
        while let parent = node.mountParent {
            if parent.kind == "list" {
                kept = node.renewals > 0 && presenter?.collections.owns(parent.id) == true
                break
            }
            node = parent
            if let f = fast?.mountParent {
                if f === node { break }
                fast = f.mountParent
                if fast === node { break }
            } else {
                fast = nil
            }
        }
        keptRowCache = (NodeView.mountEpoch, kept)
        return kept
    }

    /// Too few pixels to repay a surface. Such text draws whole rather than in
    /// bands admitted as it scrolls: bands, and their visit per frame, are for
    /// paragraphs too large to paint at once. HDR text is never small: only a
    /// raster's layers follow `dynamic-range-limit` (LLP 1100 D8).
    var textIsSmall: Bool {
        // The page's scale (the window's backing, the page zoom), not
        // `pixelScale`: this is a threshold asked of every visible paragraph
        // on every text refresh, where the walk to the window that
        // `pixelScale` takes was the costliest question.
        let scale = window.map { $0.backingScaleFactor * (presenter?.viewport.magnification ?? 1) } ?? 2
        if let cached = textSmallCache,
           cached.size == bounds.size, cached.scale == scale,
           cached.mount == NodeView.mountEpoch, cached.style == textStyleEpoch {
            return cached.small
        }
        let small: Bool
        if bounds.width * bounds.height * scale * scale < (inKeptRow ? TextRasterizer.minPixelsInList : TextRasterizer.minPixels) {
            small = !(isParagraph && paragraphHeadroom(drawing: true) > 1)
        } else {
            small = false
        }
        textSmallCache = (bounds.size, scale, NodeView.mountEpoch, textStyleEpoch, small)
        return small
    }

    /// Whether the pump still owes this paragraph pixels.
    var needsTextRaster: Bool {
        if textRasterFailed, textRasterKey != nil, textRasterNamespaceCurrent { return false }
        if textRaster == nil, textRasterOverflowLayer == nil, !NodeView.hasCanvasOverlays, textIsSmall { return false }
        return !textRasterReady || textRasterKey == nil || textRasterPending || !textRasterNamespaceCurrent
    }

    /// The box a raster was painted for is gone — the layer would stretch its
    /// surface to whatever the paragraph is now. Retire the key so the pump
    /// asks a worker for pixels at the new geometry. AppKit's own dirty flag
    /// cannot be that record: a paragraph resized while it is off screen is
    /// not redrawn there, and an `ensure` that finds every worker busy
    /// declines after `updateLayer` has already cleared the flag. The old
    /// pixels stay up until the new ones replace them, as `invalidateText`
    /// leaves them for a changed paragraph.
    func textRasterGeometryChanged() {
        guard isParagraph || textRaster != nil || textRasterOverflowLayer != nil || textRasterKey != nil || textRasterPending else { return }
        // A worker will replace accepted pixels only while this node remains
        // eligible. Crossing to draw must retire both the surface and any
        // overflow/shadow sublayer before AppKit chooses its display path.
        if textRaster != nil, !canRasterText {
            dropTextRaster()
            needsDisplay = true
            return
        }
        if let key = textRasterKey, key.size == bounds.size, key.box == paragraphBox(),
           key.scale == (pixelScale ?? 2) { return }
        let hadKey = textRasterKey != nil || textRaster != nil
        textRasterKey = nil
        textRasterNamespace = nil
        textRasterPending = false
        presenter?.textWorkOwed.insert(id)
        // Position the accepted surface at its original dimensions immediately;
        // the node's new frame must never stretch old glyphs.
        if textRaster != nil { presentTextRaster() }
        if hadKey, rastersText {
            needsDisplay = true
            presenter?.requestTextPublication()
        }
    }

    func useTextStrips() {
        textRasterUsesStrips = true
        needsDisplay = true
    }

    func showTextRaster(_ image: IOSurface?, for key: TextRasterKey, frame: CGRect? = nil, cast: IOSurface? = nil, deferOffscreen: Bool = false) {
        // An urgent paint can overtake its worker. Keep the accepted surface
        // instead of committing identical pixels again when that worker ends.
        guard textRasterKey == key, !textRasterReady else { return }
        guard let image else {
            let namespace = textRasterNamespace
            dropTextRaster()
            textRasterKey = key
            textRasterNamespace = namespace
            textRasterFailed = true
            needsDisplay = true
            // A synchronous failure can occur inside updateLayer, whose dirty
            // flag AppKit is about to clear. Ask again after that display pass,
            // now through draw. A late successful worker can still replace it.
            DispatchQueue.main.async { [weak self] in
                guard let self, self.textRasterFailed, self.textRasterKey == key else { return }
                self.needsDisplay = true
            }
            return
        }
        textRasterFailed = false
        textRasterUsesStrips = false
        textRaster = image
        textRasterCast = cast
        textRasterScale = key.scale
        textRasterFrame = frame ?? CGRect(origin: .zero, size: key.size)
        textRasterReady = true
        guard rastersText else { return }
        if deferOffscreen, let presenter, !presenter.textIsVisible(self) {
            textRasterPending = true
            presenter.textWorkOwed.insert(id)
            presenter.requestTextPublication()
        } else { presentTextRaster() }
    }

    /// Fitting ink uses the view's contents. Overflow ink needs a positioned
    /// sublayer so it can escape the layout box, subject to authored clipping.
    func presentTextRaster() {
        guard !textRasterUsesStrips, let layer, let surface = textRaster else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        // A `text-shadow` is cast by a sublayer of its own: the view's layer
        // would cast its box too (LLP 1077 D3).
        let shadow = textRasterKey.flatMap { $0.spec.hdrShadow == nil ? $0.spec.shadow : nil }
        // HDR ink too needs its own layer, for its range (LLP 1100 D8).
        let headroom = TextRasterJob.headroom(of: surface)
        let host = clipBox?.layer ?? layer
        if clipBox == nil, textRasterFrame == CGRect(origin: .zero, size: bounds.size), shadow == nil, headroom <= 1, textRasterCast == nil {
            textRasterOverflowLayer?.dropTextCast(); textRasterOverflowLayer?.removeFromSuperlayer()
            textRasterOverflowLayer = nil
            layer.contentsScale = textRasterScale
            layer.contentsGravity = .resize
            layer.contents = surface
            layer.applyTextRange(headroom: headroom, limit: style["dynamic_range_limit"]?.string)
        } else {
            layer.contents = nil
            layer.applyTextRange(headroom: 0, limit: style["dynamic_range_limit"]?.string)
            let ink = textRasterOverflowLayer ?? CALayer()
            if ink.superlayer !== host { host.addSublayer(ink) }
            textRasterOverflowLayer = ink
            ink.frame = textRasterFrame
            ink.contentsScale = textRasterScale
            ink.contentsGravity = .resize
            ink.contents = surface
            TextShadowLayer.apply(shadow, to: ink)
            ink.applyTextRange(headroom: headroom, limit: style["dynamic_range_limit"]?.string)
            ink.applyTextCast(textRasterCast, headroom: textRasterCast.map(TextRasterJob.headroom) ?? 0, limit: style["dynamic_range_limit"]?.string)
        }
        textRasterPending = false
        CATransaction.commit()
        presenter?.boxFilters?.changed(self)
        repaintThrough()
    }

    func dropTextRaster() {
        textRasterOverflowLayer?.dropTextCast(); textRasterOverflowLayer?.removeFromSuperlayer()
        textRasterOverflowLayer = nil
        if textRaster != nil { layer?.contents = nil }
        layer?.setValue(nil, forKey: CALayer.textHeadroomKey)
        textRaster = nil; textRasterCast = nil
        textRasterKey = nil
        textRasterNamespace = nil
        textRasterReady = false
        textRasterFailed = false
        textRasterPending = false
        textRasterUsesStrips = false
        presenter?.textWorkOwed.insert(id)
    }
}

nonisolated(unsafe) private var textRasterCastKey: UInt8 = 0

extension NodeView {
    /// An HDR `text-shadow`'s own surface (`TextRasterImage.cast`).
    var textRasterCast: IOSurface? {
        get { objc_getAssociatedObject(self, &textRasterCastKey) as? IOSurface }
        set { objc_setAssociatedObject(self, &textRasterCastKey, newValue, .OBJC_ASSOCIATION_RETAIN_NONATOMIC) }
    }
}
#endif
