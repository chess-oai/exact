// @ref LLP 1044.000 §6 S3(d) — reader paragraphs use the region text service.
#if os(macOS)
import AppKit
import CExact

/// Scroll demand is sampled independently of draws and worker completion. Keep
/// the last velocity through repeated observations of the same scroll position.
struct RegionReaderTravel {
    private var previous: (top: CGFloat, time: Double)?
    private var velocity: CGFloat = 0
    mutating func sample(_ top: CGFloat, at now: Double) -> CGFloat {
        defer {
            if previous == nil || previous!.top != top { previous = (top, now) }
        }
        guard let previous else { return 0 }
        let elapsed = now - previous.time
        if top != previous.top, elapsed > 0 {
            let speed = (top - previous.top) / max(elapsed, 1.0 / 120)
            velocity = elapsed > 0.15 || speed * velocity <= 0 ? speed : (velocity + speed) / 2
        } else if elapsed > 0.15 { velocity = 0 }
        return velocity
    }
}

struct RegionReaderBand {
    let y: CGFloat
    let height: CGFloat
    let neededTop: CGFloat
    let neededBottom: CGFloat
    init(top: CGFloat, visible: CGFloat, steadyHeight: CGFloat, capacity: CGFloat,
         velocity: CGFloat, scale: Int) {
        let q = CGFloat(scale)
        // Budget both the viewport and time to prepare its successor. At rest
        // keep S3(d)'s small admission; travel spends the existing 32 MiB cap.
        height = floor(min(capacity, 16384 / q, velocity == 0 ? steadyHeight
            : max(steadyHeight, visible + abs(velocity) * 0.18 + 128)) * q) / q
        let extra = max(0, height - visible)
        let trail = min(128, extra / 4)
        let before = velocity > 0 ? trail : velocity < 0 ? extra - trail : extra / 2
        y = max(0, floor((top - before) * q) / q)
        // Refill with half the lead still in hand, not when pixels become
        // visible. A stopped viewport does not churn symmetric overscan.
        neededTop = max(0, top - (velocity < 0 ? before / 2 : 0))
        neededBottom = top + visible + (velocity > 0 ? (extra - before) / 2 : 0)
    }
    func covered(by request: RegionRasterRequest) -> Bool {
        request.scroll.y <= neededTop && request.scroll.y + request.size.height >= neededBottom
    }
}

/// Durations of outermost signposted reader work on the UI executor. A sliding
/// display-length interval is stricter than choosing favorable frame boundaries.
enum RegionReaderTiming {
    private static var depth = 0
    private static var started = 0.0
    private static var intervals: [(Double, Double)] = []
    private(set) static var maximumFrameSeconds = 0.0
    static func reset() { intervals.removeAll(); maximumFrameSeconds = 0 }
    static func begin() {
        precondition(Thread.isMainThread)
        if depth == 0 { started = CACurrentMediaTime() }
        depth += 1
    }
    static func end() {
        depth -= 1
        guard depth == 0 else { return }
        let now = CACurrentMediaTime(), cutoff = now - 1.0 / 60
        intervals.removeAll { $0.1 <= cutoff }
        intervals.append((started, now))
        maximumFrameSeconds = max(maximumFrameSeconds, intervals.reduce(0) { $0 + $1.1 - max(cutoff, $1.0) })
    }
}

/// UI receipt for one paragraph allocation, across its revisions. CoreText and the ink index
/// remain in RegionService; this owner receives compact geometry and viewport pixels.
final class RegionReaderParagraph {
    let view: UInt32
    let index: UInt32
    let generation: UInt32
    private(set) var revision: UInt64
    private var estimatedBytes: Int
    private var lineHeight: CGFloat
    private var fontSize: CGFloat
    private weak var node: NodeView?
    private var source: RegionTextSource?
    private var candidate: RegionArtifact?
    /// The geometry of the pixels shown (`raster`).
    private(set) var accepted: RegionArtifact?
    private(set) var raster: RegionRaster?
    /// `accepted` and `raster` were made from a source this paragraph no
    /// longer has (another revision, line scale or font catalog). They stay
    /// up, as at a width change, until the replacement's pixels publish
    /// with its geometry; until then the paragraph's geometry is pending.
    private var superseded = false
    /// The accepted geometry, when it was shaped from the present source.
    var settled: RegionArtifact? { superseded ? nil : accepted }
    private var image: CGImage?
    private var imageFrame = CGRect.zero
    private let ink = CALayer()
    private var wantedWidth: CGFloat = 0
    private var shapeWidth: CGFloat?
    private var serial: UInt64 = 0
    private var wantedRaster: RegionRasterRequest?
    private var wantedSelection: RegionSelectionRequest?
    private var selectionGeometry: [RegionSelectionSnapshot] = []
    private var failed: String?
    private lazy var service = RegionService { [weak self] in self?.receive($0) }
    private var profile: NativeProfile?
    private var profileSpace: CGColorSpace?
    private let profileAccount = NativeProfileAccount()
    private var publishing = false
    private var maxDemand = 0.0, maxPublish = 0.0, maxDraw = 0.0
    private struct ViewportScroll: Equatable {
        let scrollY: CGFloat
        let visibleTop: CGFloat
    }
    private struct CandidateAnchor {
        let top: CGFloat
        let rasterTop: CGFloat
        let viewport: ViewportScroll
    }
    private var candidateAnchor: CandidateAnchor?
    private var pointRequest: RegionPointRequest?
    private var pointReply: ((Int?, String?) -> Void)?
    private(set) var waitingForPixels = false
    private var pixelRetries = 0
    private var travel = RegionReaderTravel()

    init(_ request: ExactMeasureRequest, bytes: Int) {
        view = request.view; index = request.node_index; generation = request.node_generation
        revision = request.revision; estimatedBytes = bytes
        fontSize = CGFloat(request.strut.font_size)
        lineHeight = Self.lineHeight(request)
    }
    private static func lineHeight(_ r: ExactMeasureRequest) -> CGFloat {
        r.strut.has_line_height != 0 ? CGFloat(r.strut.line_height) : CGFloat(r.strut.font_size) * 1.2
    }
    deinit { service.close(); ink.removeFromSuperlayer() }
    func matches(_ r: ExactMeasureRequest) -> Bool {
        index == r.node_index && generation == r.node_generation && revision == r.revision
    }
    /// Another revision of this paragraph (its text, its style, a line
    /// scale: `TextEngine.setLineScale`) is shaped again by this receipt,
    /// which keeps what it shows until the replacement publishes.
    func revise(_ request: ExactMeasureRequest, bytes: Int) {
        precondition(index == request.node_index && generation == request.node_generation, "another node's paragraph")
        assert(revision != request.revision, "a known revision is measured, not revised")
        revision = request.revision; estimatedBytes = bytes
        fontSize = CGFloat(request.strut.font_size)
        lineHeight = Self.lineHeight(request)
        // The kernel is measuring, and a callback main serves for the owner
        // can tell the owner nothing (LLP 1072 T5): a pending point's answer
        // (a selection, its events) waits for main's next turn.
        if let reply = pointReply {
            pointReply = nil; pointRequest = nil
            DispatchQueue.main.async { reply(nil, nil) }
        }
        invalidatePaint()
    }
    func metrics(width: CGFloat) -> ExactMetrics {
        if let p = settled?.metadata, p.offeredWidth == width {
            return ExactMetrics(width: Float(p.width), height: Float(p.height), baseline: Float(p.firstBaseline))
        }
        // Pending geometry is never painted as text. Preserve the accepted
        // logical extent while intermediate widths or a new source replace demand.
        let height = accepted?.metadata.height
            ?? max(lineHeight, ceil(CGFloat(estimatedBytes) * fontSize * 0.5 / max(1, width)) * lineHeight)
        return ExactMetrics(width: Float(width), height: Float(height), baseline: -2)
    }

    /// The source is captured again at the next update. What shows stays up
    /// until the replacement publishes (`superseded`).
    func invalidatePaint() {
        guard source != nil else { return }
        service.reset()
        source = nil; candidate = nil
        superseded = accepted != nil
        shapeWidth = nil; wantedRaster = nil; candidateAnchor = nil; failed = nil
        wantedSelection = nil; selectionGeometry = []
        waitingForPixels = false
        travel = RegionReaderTravel()
        let reply = pointReply; pointReply = nil; pointRequest = nil
        reply?(nil, nil)
    }

    /// Drop displayed pixels immediately when CSS `visibility` hides this
    /// paragraph or an inline run inside it, without waiting for a replacement
    /// worker to publish.
    func retireHiddenPixels() {
        precondition(Thread.isMainThread)
        invalidatePaint()
        assert(source == nil && (accepted == nil || superseded), "retired reader must stay superseded while keeping accepted metrics")
        raster = nil; image = nil; imageFrame = .zero
        if ink.superlayer != nil || ink.contents != nil {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            ink.contents = nil
            ink.removeFromSuperlayer()
            CATransaction.commit()
        }
    }

    /// The list rebound this view to another item (`RenewMac.swift`): drop
    /// every pixel and geometry kept from the previous item so nothing of it
    /// shows while the new item shapes.
    func renew() {
        precondition(Thread.isMainThread)
        if source != nil || accepted != nil || candidate != nil || raster != nil
            || shapeWidth != nil || wantedRaster != nil || wantedSelection != nil
            || pointRequest != nil || failed != nil {
            service.reset()
        }
        source = nil; candidate = nil; accepted = nil; raster = nil; superseded = false
        image = nil; imageFrame = .zero
        if ink.superlayer != nil || ink.contents != nil {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            ink.contents = nil
            ink.removeFromSuperlayer()
            CATransaction.commit()
        }
        wantedWidth = 0; shapeWidth = nil; wantedRaster = nil; candidateAnchor = nil; failed = nil
        wantedSelection = nil; selectionGeometry = []
        waitingForPixels = false
        travel = RegionReaderTravel()
        profile = nil; profileSpace = nil
        let reply = pointReply; pointReply = nil; pointRequest = nil
        reply?(nil, nil)
    }

    /// Called during kernel measurement (inside `Owner.shared.callMain`,
    /// LLP 1072 T5) right before this paragraph leaves `readerParagraphs`:
    /// drop its layer without CA cross-fade and defer any pending hit-test
    /// reply to main's next turn.
    func discardForMeasure() {
        precondition(Thread.isMainThread)
        if let reply = pointReply {
            pointReply = nil; pointRequest = nil
            DispatchQueue.main.async { reply(nil, nil) }
        }
        if ink.superlayer != nil || ink.contents != nil {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            ink.contents = nil
            ink.removeFromSuperlayer()
            CATransaction.commit()
        }
        service.close()
    }
    var diagnostics: [String: Any] {
        ["id": view, "pending": waitingForPixels || failed != nil || settled?.metadata.offeredWidth != wantedWidth,
         "width": accepted?.metadata.offeredWidth ?? 0, "wantedWidth": wantedWidth,
         "height": accepted?.metadata.height ?? 0, "lines": accepted?.metadata.lines.count ?? 0,
         "utf16": accepted?.metadata.source.utf16Count ?? 0, "sha256": accepted?.metadata.sourceSHA256 ?? "",
         "viewportY": raster?.request.scroll.y ?? 0, "viewportHeight": raster?.request.size.height ?? 0,
         "maxDemandMs": maxDemand * 1000, "maxPublishMs": maxPublish * 1000, "maxDrawMs": maxDraw * 1000,
         "pixelRetries": pixelRetries, "pixelBytes": service.pixels.stats.bytes,
         "failure": failed as Any? ?? NSNull()]
    }

    func update(_ node: NodeView, afterFrame: Bool = false) {
        RegionReaderTiming.begin()
        defer { RegionReaderTiming.end() }
        defer { present(in: node) }
        let started = CACurrentMediaTime()
        let post = Presenter.signposts.beginInterval("reader-demand")
        defer {
            Presenter.signposts.endInterval("reader-demand", post)
            maxDemand = max(maxDemand, CACurrentMediaTime() - started)
        }
        guard !publishing, node.window != nil, node.flowShapes.isEmpty else { return }
        if afterFrame { waitingForPixels = false }
        self.node = node
        // Captured exactly once after the native batch supplies resolved paint.
        // The measure callback never shapes or copies the giant source.
        if source == nil, let engine = node.text {
            let spec = node.paragraphSpec()
            source = RegionTextSource.capture(spec, engine: engine)
        }
        guard let source, failed == nil else { return }
        let space = source.rasterFormat.space
        if profileSpace != space {
            // A superseded raster may still own the old profile. Drop only
            // this paragraph's reference before asking for its replacement.
            profile = nil; profileSpace = nil
            guard !waitingForPixels else { return }
            let captured = NativeProfile.capture(original: space, data: space.copyICCData(), account: profileAccount)
            guard let owner = captured.owner else {
                if captured.refusal == .capacity {
                    waitingForPixels = true
                    node.presenter?.requestTextPublication()
                } else { failed = "Text colour profile could not be retained" }
                return
            }
            profile = owner; profileSpace = space
        }
        let width = CGFloat(Float(node.contentBox().width))
        guard width > 0 else { return }
        wantedWidth = width
        if let candidate, candidate.metadata.offeredWidth != width {
            self.candidate = nil; candidateAnchor = nil; wantedRaster = nil
        }
        if candidate?.metadata.offeredWidth != width && settled?.metadata.offeredWidth != width {
            if shapeWidth != width {
                serial += 1
                shapeWidth = width
                candidate = nil; candidateAnchor = nil; wantedRaster = nil
                service.updateShapeRequest(serial, generation: 0)
                service.submit(.shape(RegionShapeRequest(id: serial, sourceID: revision, source: source,
                    width: width, height: -1, generation: 0, compact: true)))
            }
            return
        }
        // Returning to the accepted width supersedes an unstarted width job too.
        if settled?.metadata.offeredWidth == width { shapeWidth = nil }
        requestViewport()
    }

    private func requestViewport() {
        guard let node, let artifact = pointRequest == nil ? candidate ?? settled : settled,
              failed == nil, let profile else { return }
        if let anchor = candidateAnchor, Self.viewportScroll(of: node) != anchor.viewport {
            candidateAnchor = nil
            if pointRequest == nil { wantedRaster = nil }
        }
        let ranges = node.presenter?.selection.rectangleRanges(node) ?? []
        if !ranges.isEmpty, !ranges.allSatisfy({ range in selectionGeometry.contains { $0.artifact == artifact.id && $0.range == range } }) {
            let request = RegionSelectionRequest(artifact: artifact.id, ranges: ranges)
            if wantedSelection != request {
                wantedSelection = request
                service.submit(.selection(request))
            }
            return
        }
        guard !waitingForPixels else { return }
        let p = artifact.metadata
        let content = node.contentBox()
        let port = node.presenter?.textScrollportRect(node) ?? node.visibleRect
        guard !port.isEmpty, port.minY.isFinite else { return }
        let scale = Int((node.pixelScale ?? 2).rounded(.up))
        // Overscan within the existing pixel budget, always horizontally bounded
        // even when CSS normal lets a million-character word overflow.
        let currentTop = max(0, port.minY - content.minY)
        let top: CGFloat
        var visibleHeight = port.height
        if pointRequest == nil, let anchor = candidateAnchor {
            top = anchor.rasterTop
        } else if pointRequest == nil, let candidate, artifact.id == candidate.id,
                  let scroll = node.enclosingScrollView,
                  let document = scroll.documentView,
                  let viewportState = Self.viewportScroll(of: node) {
            let currentHeight = accepted?.metadata.height ?? CGFloat(metrics(width: p.offeredWidth).height)
            let predictedDocMaxY = Self.predictedDocumentMaxY(for: node, in: document, oldHeight: currentHeight, nextHeight: p.height)
            let clampedScrollY = Self.constrainScrollY(viewportState.scrollY, in: scroll,
                                                       documentMinY: document.frame.minY, documentMaxY: predictedDocMaxY)
            // Downward scroll clamping from a shrinking document shifts the band up;
            // elastic top overscroll (`clampedScrollY > scrollY`) snaps back on layout
            // refit and exposes more of the paragraph's top below the current clip.
            top = max(0, currentTop + min(0, clampedScrollY - viewportState.scrollY))
            if clampedScrollY > viewportState.scrollY {
                let postClamp = port.height + (clampedScrollY - viewportState.scrollY)
                visibleHeight = min(max(0, p.height - top), min(scroll.contentView.bounds.height, postClamp))
            }
        } else {
            top = currentTop
        }
        assert(top.isFinite && top >= 0, "reader viewport top must be finite and non-negative")
        let width = ceil(min(p.offeredWidth + 64, port.width + 64) * CGFloat(scale)) / CGFloat(scale)
        let format = source?.rasterFormat.deep == true ? RegionRasterRequest.extendedFormat : RegionRasterRequest.compositedFormat
        let rowBytes = CGFloat(RegionRasterRequest.stride(width: Int(width * CGFloat(scale)), format: format) * scale)
        let overscan = floor(CGFloat(8 * 1024 * 1024) / rowBytes * CGFloat(scale)) / CGFloat(scale)
        let capacity = floor(CGFloat(RegionRasterRequest.maximumPixelLimit) / rowBytes * CGFloat(scale)) / CGFloat(scale)
        let visible = ceil(visibleHeight * CGFloat(scale)) / CGFloat(scale)
        guard capacity >= visible else { failed = "Text viewport exceeds region pixel budget"; return }
        let velocity = candidate == nil && pointRequest == nil
            ? travel.sample(top, at: CACurrentMediaTime()) : 0
        let band = RegionReaderBand(top: top, visible: visible,
            steadyHeight: max(visible, min(overscan, visible * 2)), capacity: capacity,
            velocity: velocity, scale: scale)
        let box = CGRect(x: 0, y: 0, width: p.offeredWidth, height: p.height)
        let selection = node.presenter?.selection.range(node) ?? NSRange(location: 0, length: 0)
        // The ordinary paragraph's fill and selected glyphs (`TextSelection.fill`,
        // `ink`), here too. Nothing selected fills nothing, so its colour is fixed
        // and a change of focus repaints only a band that shows a selection.
        let focused = PageFacts.hasFocus(node.window)
        let selected = selection.length > 0 ? TextSelection.rasterColors(focused: focused, in: node.effectiveAppearance, space: .sRGB) : nil
        let next = RegionRasterRequest(serial: serial + 1, publication: artifact.id, generation: 0,
            rows: [RegionPaintRow(artifact: artifact.id, box: box, selection: selection,
                selectionRanges: node.presenter?.selection.rectangleRanges(node) ?? [])],
            scroll: CGPoint(x: -32, y: band.y), size: CGSize(width: width, height: band.height), scale: scale,
            profile: profile, format: format,
            // The existing view owns CSS backgrounds, including rounded corners
            // and opacity. Overflow ink must not repaint its ancestor's box.
            background: [0, 0, 0, 0],
            selectionColor: selected ?? [0, 0, 0, 0],
            interaction: pointRequest, pixelLimit: RegionRasterRequest.maximumPixelLimit, headroom: source?.rasterFormat.headroom ?? 0)
        if let old = wantedRaster, old.sameOutput(as: next) { return }
        // A useful in-flight band must be allowed to arrive while the viewport
        // moves. Replacing its serial on every scroll tick can starve publication.
        // Jumps, selections (their colour too) and width/source changes still supersede it.
        if pointRequest == nil, let old = wantedRaster, old.interaction == nil,
           old.publication == next.publication, old.rows == next.rows, old.selectionColor == next.selectionColor,
           old.size.width == width, old.scale == scale,
           old.scroll.y <= top + visible, old.scroll.y + old.size.height >= top {
            return
        }
        if pointRequest == nil, let raster, raster.request.publication == artifact.id,
           raster.request.rows == next.rows, raster.request.selectionColor == next.selectionColor,
           raster.request.size.width == next.size.width,
           raster.request.scale == scale,
           band.covered(by: raster.request) {
            return
        }
        guard next.bytes != nil else { failed = "Text viewport exceeds region pixel budget"; return }
        serial += 1; wantedRaster = next
        service.submit(.raster(next))
    }

    private func receive(_ answer: RegionAnswer) {
        RegionReaderTiming.begin()
        defer { RegionReaderTiming.end() }
        let started = CACurrentMediaTime()
        let post = Presenter.signposts.beginInterval("reader-publish")
        defer {
            Presenter.signposts.endInterval("reader-publish", post)
            maxPublish = max(maxPublish, CACurrentMediaTime() - started)
        }
        guard let node, node.text?.readerParagraphs[view] === self else { return }
        switch answer {
        case .pixelsBusy(let request):
            guard wantedRaster?.serial == request.serial else { return }
            // AppKit's previous draw can still own the old provider. Keep its
            // accounting charged and retry on the display link, never in a spin.
            wantedRaster = nil; waitingForPixels = true
            pixelRetries += 1
            node.presenter?.requestTextPublication()
        case .shape(let artifact):
            guard artifact.metadata.offeredWidth == wantedWidth else { update(node); return }
            shapeWidth = nil; candidate = artifact
            candidateAnchor = anchoredTop(artifact.metadata)
            requestViewport()
        case .selection(let request, let snapshots):
            guard wantedSelection == request, (candidate ?? settled)?.id == request.artifact else { return }
            wantedSelection = nil; selectionGeometry = snapshots
            node.presenter?.selection.readerGeometryReady()
            requestViewport()
        case .raster(let value):
            if let reply = value.interaction, reply.query == pointRequest {
                let complete = pointReply
                pointRequest = nil; pointReply = nil; wantedRaster = nil
                complete?(reply.index, reply.link)
                // The hit belongs to the displayed width. A candidate width
                // may have arrived meanwhile; its pixels still publish whole.
                update(node)
                return
            }
            guard wantedRaster?.serial == value.request.serial,
                  let artifact = candidate ?? settled, value.request.publication == artifact.id,
                  artifact.metadata.offeredWidth == wantedWidth else { return }
            if let anchor = candidateAnchor, Self.viewportScroll(of: node) != anchor.viewport {
                candidateAnchor = nil
                wantedRaster = nil
                requestViewport()
                return
            }
            guard let image = MainActor.assumeIsolated({ value.image() }) else { return }
            let changed = accepted?.id != artifact.id
            let anchor = candidateAnchor
            accepted = artifact; candidate = nil; candidateAnchor = nil; superseded = false
            if changed { travel = RegionReaderTravel() }
            raster = value; self.image = image
            imageFrame = CGRect(origin: value.request.scroll, size: value.request.size)
            wantedRaster = nil
            if !value.selectionSnapshots.isEmpty { node.presenter?.selection.readerGeometryReady() }
            publishing = true
            if changed, let session = node.presenter?.session {
                session.apply(session.runtime.textReady(index: index, generation: generation, revision: revision))
                if let anchor, let scroll = node.enclosingScrollView, let document = scroll.documentView {
                    let clip = scroll.contentView
                    let anchorY = node.convert(CGPoint(x: 0, y: node.contentBox().minY + anchor.top), to: document).y
                    // Apply the anchor's shift in document coordinates to the inner scroll
                    // origin so an outer scroller's clip inset is preserved rather than added.
                    let wantedY = anchor.viewport.scrollY + (anchorY - anchor.viewport.visibleTop)
                    if anchorY.isFinite, wantedY.isFinite {
                        let r = scroll.scrollRange
                        let target = CGPoint(x: clip.bounds.minX, y: min(r.maxY, max(r.minY, wantedY)))
                        if abs(clip.bounds.minY - target.y) > 1e-6 {
                            clip.scroll(to: target)
                            scroll.reflectScrolledClipView(clip)
                        }
                    }
                }
            }
            publishing = false
            let composited = present(in: node)
            if changed || !composited { node.needsDisplay = true }
            // A moving layer has already published. Only a new width needs
            // the pump's settled geometry, or a draw/canvas needs repainting.
            // Pixel-capacity retries retain their own display wake above.
            if changed || !composited { node.presenter?.requestTextPublication() }
            // Width publication just refit and anchored the native viewport.
            // Its existing display wake observes the settled geometry; a moving
            // band, or a viewport shifted past the published band, asks at once.
            if !changed || !coversVisibleViewport(value, node: node, height: artifact.metadata.height) {
                requestViewport()
            }
        case .abandoned:
            shapeWidth = nil; update(node)
        case .nativeFlow(let request):
            guard request.width == wantedWidth else { return }
            failed = "incomplete text flow"
            node.needsDisplay = true
        case .refused(let job, let reason):
            switch job {
            case .selection(let request): guard wantedSelection == request else { return }
            case .shape(let request): guard request.width == wantedWidth else { return }
            case .raster(let request): guard request.serial == wantedRaster?.serial else { return }
            }
            failed = reason
            node.presenter?.session?.log("reader region: \(reason)")
            node.needsDisplay = true
        }
    }

    /// A band moves with the document as composited pixels. Drawing it through
    /// NodeView's backing store replays and uploads newly exposed strips during
    /// AppKit's scroll synchronization, even though the worker already painted it.
    var hasPixels: Bool { image != nil && failed == nil }
    @discardableResult
    func present(in node: NodeView) -> Bool {
        guard hasPixels, !node.hidesAllParagraphText, !Capture.capturing, node.canvasAbove == nil,
              let host = node.clipBox?.layer ?? node.layer, let surface = raster?.pixels.surface else {
            let wasAttached = ink.superlayer != nil
            if wasAttached || ink.contents != nil {
                CATransaction.begin()
                CATransaction.setDisableActions(true)
                ink.contents = nil
                ink.removeFromSuperlayer()
                CATransaction.commit()
                if wasAttached && Capture.capturing { node.presenter?.requestTextPublication() }
            }
            return false
        }
        let box = node.paragraphBox()
        let frame = imageFrame.offsetBy(dx: box.minX, dy: box.minY)
        guard ink.superlayer !== host || ink.frame != frame || (ink.contents as AnyObject?) !== surface else { return true }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if ink.superlayer !== host { host.addSublayer(ink) }
        ink.frame = frame
        ink.contentsScale = CGFloat(raster?.request.scale ?? 2)
        ink.contents = surface
        ink.applyTextRange(headroom: raster?.request.headroom, limit: node.style["dynamic_range_limit"]?.string)
        CATransaction.commit()
        return true
    }

    private static func viewportScroll(of node: NodeView) -> ViewportScroll? {
        guard let scroll = node.enclosingScrollView,
              let document = scroll.documentView else { return nil }
        let scrollY = scroll.contentView.bounds.minY
        let visible = document.visibleRect
        guard scrollY.isFinite, !visible.isEmpty, visible.minY.isFinite else { return nil }
        return ViewportScroll(scrollY: scrollY, visibleTop: visible.minY)
    }

    private static func predictedDocumentMaxY(for node: NodeView, in document: NSView,
                                              oldHeight: CGFloat, nextHeight: CGFloat) -> CGFloat {
        let current = document.frame.maxY
        guard abs(node.contentBox().height - oldHeight) <= 1 else { return current }
        let nodeBottom = node.convert(CGPoint(x: 0, y: node.bounds.maxY), to: document).y
        guard nodeBottom.isFinite, nodeBottom <= current + 1 else { return current }
        return max(document.frame.minY, current + (nextHeight - oldHeight))
    }

    /// Constrain a scroll origin vertically against a document span, matching
    /// `NSClipView.constrainBoundsRect` so band selection and publication agree.
    /// `NSClipView.contentInsets` is already stored in magnified document coordinates.
    private static func constrainScrollY(_ wantedY: CGFloat, in scroll: NSScrollView,
                                         documentMinY: CGFloat, documentMaxY: CGFloat) -> CGFloat {
        let clip = scroll.contentView
        let inset = clip.contentInsets
        let minY = documentMinY - inset.top
        let maxY = max(minY, documentMaxY + inset.bottom - clip.bounds.height)
        let clamped = min(max(wantedY, minY), maxY)
        assert(clamped.isFinite && clamped >= minY && clamped <= maxY, "constrained reader scroll origin out of bounds")
        return clamped
    }

    private func coversVisibleViewport(_ raster: RegionRaster, node: NodeView, height: CGFloat) -> Bool {
        let port = node.presenter?.textScrollportRect(node) ?? node.visibleRect
        guard !port.isEmpty, port.minY.isFinite else { return true }
        let top = max(0, port.minY - node.contentBox().minY)
        let bottom = min(height, top + port.height)
        guard bottom > top else { return true }
        return raster.request.scroll.y <= top && raster.request.scroll.y + raster.request.size.height >= bottom
    }

    /// A width or source change follows the source offset on the top visible
    /// line, with its fractional distance from that line, when this paragraph
    /// contains the viewport's top edge. It never follows a height ratio.
    private func anchoredTop(_ next: RegionParagraph) -> CandidateAnchor? {
        guard let old = accepted?.metadata, let node,
              let scroll = node.enclosingScrollView,
              let document = scroll.documentView,
              let viewportState = Self.viewportScroll(of: node) else { return nil }
        let viewport = node.convert(document.visibleRect, from: document)
        let port = viewport.intersection(node.bounds)
        guard !port.isEmpty, port.minY.isFinite else { return nil }
        let content = node.contentBox()
        // Anchor only when the viewport's top edge lies inside this paragraph's
        // text; an offscreen paragraph or one starting below that edge keeps the
        // current scroll and requests pixels at its visible position.
        guard viewport.minY > content.minY, viewport.minY < content.maxY else { return nil }
        let top = viewport.minY - content.minY
        guard top < old.height, let line = old.lineIndex(at: top) else { return nil }
        let sourceOffset = old.sourceIndex(old.lines[line].range.location)
        guard !next.lines.isEmpty, sourceOffset < next.source.utf16Count else { return nil }
        let offset = next.shapedRange(NSRange(location: sourceOffset, length: 0)).location
        var lo = 0, hi = next.lines.count
        while lo < hi {
            let mid = (lo + hi) / 2
            if NSMaxRange(next.lines[mid].range) <= offset { lo = mid + 1 } else { hi = mid }
        }
        guard lo < next.lines.count, next.lines[lo].range.location <= offset else { return nil }
        assert(old.lines.count == old.lineBottoms.count && next.lines.count == next.lineBottoms.count)
        let before = line == 0 ? 0 : old.lineBottoms[line - 1]
        let after = lo == 0 ? 0 : next.lineBottoms[lo - 1]
        let anchored = max(0, top + (after - before))
        assert(anchored.isFinite, "anchored reader scroll offset must be finite")
        let predictedDocMaxY = Self.predictedDocumentMaxY(for: node, in: document, oldHeight: old.height, nextHeight: next.height)
        let wantedScrollY = viewportState.scrollY + (anchored - top)
        let targetScrollY = Self.constrainScrollY(wantedScrollY, in: scroll,
                                                  documentMinY: document.frame.minY, documentMaxY: predictedDocMaxY)
        let rasterTop = max(0, top + (targetScrollY - viewportState.scrollY))
        assert(rasterTop.isFinite, "anchored reader raster offset must be finite")
        return CandidateAnchor(top: anchored, rasterTop: rasterTop, viewport: viewportState)
    }

    func draw(_ node: NodeView, in context: CGContext, dirty: CGRect) {
        RegionReaderTiming.begin()
        defer { RegionReaderTiming.end() }
        let started = CACurrentMediaTime()
        let post = Presenter.signposts.beginInterval("reader-draw"), phase = HostPhases.shared.begin(.draw)
        defer {
            Presenter.signposts.endInterval("reader-draw", post)
            HostPhases.shared.end(phase)
            maxDraw = max(maxDraw, CACurrentMediaTime() - started)
        }
        update(node)
        guard !node.hidesAllParagraphText else { return }
        let box = node.contentBox()
        if let image, failed == nil {
            let frame = imageFrame.offsetBy(dx: box.minX, dy: box.minY)
            context.saveGState()
            context.translateBy(x: frame.minX, y: frame.maxY)
            context.scaleBy(x: 1, y: -1)
            context.draw(image, in: CGRect(origin: .zero, size: frame.size))
            context.restoreGState()
        } else {
            let label = failed == nil ? "Preparing text…" : "Text unavailable"
            (label as NSString).draw(at: CGPoint(x: box.minX, y: max(box.minY, dirty.minY)),
                withAttributes: [.font: NSFont.systemFont(ofSize: 13), .foregroundColor: NSColor.secondaryLabelColor])
        }
    }

    func selectionRects(_ range: NSRange) -> [CGRect]? {
        guard let artifact = candidate ?? settled else { return nil }
        return selectionGeometry.first { $0.artifact == artifact.id && $0.range == range }?.rects
    }

    func offset(at point: CGPoint, node: NodeView) -> Int? {
        guard let accepted = settled, let raster else { return nil }
        let p = accepted.metadata
        let box = CGRect(origin: node.contentBox().origin, size: CGSize(width: p.offeredWidth, height: p.height))
        return p.cachedIndex(at: point, in: box, artifact: accepted.id, hits: raster.hits)
    }

    /// A huge overflowing line can exceed the bounded caret cache. Ask the
    /// existing raster worker for this exact point rather than guessing a caret
    /// or bringing its CTLine onto the UI executor. New motion replaces old.
    func resolveOffset(at point: CGPoint, node: NodeView, reply: @escaping (Int?, String?) -> Void) {
        guard let accepted = settled else { reply(nil, nil); return }
        let p = accepted.metadata
        let box = CGRect(origin: node.contentBox().origin, size: CGSize(width: p.offeredWidth, height: p.height))
        if let index = offset(at: point, node: node) {
            reply(index, p.link(at: point, in: box, exactIndex: index)); return
        }
        serial += 1
        let local = CGPoint(x: point.x - box.minX, y: point.y - box.minY)
        pointRequest = RegionPointRequest(gesture: serial, sequence: 1, artifact: accepted.id,
            anchor: 0, begin: nil, point: local, terminal: true, dragged: false, selectAll: false)
        pointReply = reply
        requestViewport()
    }
}

extension TextEngine {
    /// The reader is UI-owned (LLP 1072 §8.1): its paragraphs hold layers and
    /// its timing measures main's frames. The kernel measures on the owner
    /// thread, so a request the reader may answer, or one naming a paragraph
    /// it holds, goes through the owner's one door to main; every other
    /// request is answered without the hop.
    func readerMeasureOnUI(_ request: ExactMeasureRequest) -> ExactMetrics? {
        // The painter holds the reader's paragraphs; a measurer asks it.
        let ui = painter ?? self
        if Thread.isMainThread { return ui.readerMeasure(request) }
        let held = ui.readerHolds(request.view)
        if !held {
            guard request.view != 0, request.markup != 2, request.markup != 4, request.width >= 0, request.exclusion_count == 0, request.line_clamp == 0 else { return nil }
            let bytes = UnsafeBufferPointer(start: request.runs, count: request.count).reduce(0) { $0 + $1.len }
            guard bytes >= 64 * 1024 || (bytes >= 16 * 1024 && request.count >= 256) else { return nil }
        }
        return Owner.shared.callMain { ui.readerMeasure(request) }
    }
    /// Size and run count bound the ordinary synchronous unit. Known revisions
    /// use only the request header; no source decode/hash on intermediate widths.
    func readerMeasure(_ request: ExactMeasureRequest) -> ExactMetrics? {
        guard request.view != 0, request.markup != 2, request.markup != 4, request.width >= 0, request.exclusion_count == 0, request.line_clamp == 0,
              request.text_box_trim == 0, request.text_wrap_style == 0 else {
            // Intrinsic offers retain the ordinary exact contract. Reader block
            // widths are definite; estimates never become min/max-content facts.
            // A `text-box` trim and balancing are the ordinary layout's (TextBox.swift, TextBreaks.swift).
            readerParagraphs.removeValue(forKey: request.view)?.discardForMeasure()
            return nil
        }
        if request.renewed == 0, let old = readerParagraphs[request.view], old.matches(request) {
            RegionReaderTiming.begin()
            defer { RegionReaderTiming.end() }
            return old.metrics(width: CGFloat(request.width))
        }
        let bytes = UnsafeBufferPointer(start: request.runs, count: request.count).reduce(0) { $0 + $1.len }
        guard bytes >= 64 * 1024 || (bytes >= 16 * 1024 && request.count >= 256) else {
            readerParagraphs.removeValue(forKey: request.view)?.discardForMeasure()
            return nil
        }
        RegionReaderTiming.begin()
        defer { RegionReaderTiming.end() }
        if request.renewed == 0, let old = readerParagraphs[request.view],
           old.index == request.node_index, old.generation == request.node_generation {
            old.revise(request, bytes: bytes)
            return old.metrics(width: CGFloat(request.width))
        }
        readerParagraphs.removeValue(forKey: request.view)?.discardForMeasure()
        let value = RegionReaderParagraph(request, bytes: bytes)
        readerParagraphs[request.view] = value
        return value.metrics(width: CGFloat(request.width))
    }
}

extension NodeView {
    var readerParagraph: RegionReaderParagraph? {
        guard PresentedText.readersHeld > 0, flowShapes.isEmpty, columnRecord == nil,
              presenter?.views[id] == nil || presenter?.views[id] === self else { return nil }
        return text?.readerParagraphs[id]
    }
}
#endif
