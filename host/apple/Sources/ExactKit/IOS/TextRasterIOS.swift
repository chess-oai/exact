// UIKit paragraph layers consume pixels from the same workers and paint routine
// as AppKit. Native views, inline links and accessibility keep their identities.
// Run `bun bench/scroll-pump/run.mjs` when changing text prefetch during scrolling.
// @ref LLP 1044.000 §6 S5
#if os(iOS) || os(tvOS)
import UIKit
import CoreText

final class TextRasterizer {
    private final class Work {
        weak var node: NodeView?
        let key: TextRasterKey
        let namespace: Int
        let diagnosticNode: UInt32
        /// The node's incarnation when the job was issued (LLP 1068 §4.9).
        let incarnation: UInt64
        let group = DispatchGroup()
        weak var operation: Operation?
        private let lock = NSLock()
        private enum State {
            case queued, running, abandoned, finished(TextRasterImage?), consumed
        }
        private var state = State.queued
        package init(_ node: NodeView, key: TextRasterKey, namespace: Int) {
            self.node = node; self.key = key; self.namespace = namespace; incarnation = node.incarnation
            diagnosticNode = node.id
            group.enter()
        }
        /// Claim and finish one result; cancellation can only win before the claim.
        func perform(_ render: () -> TextRasterImage?) {
            lock.lock()
            guard case .queued = state else { lock.unlock(); return }
            state = .running
            lock.unlock()
            let result = render()
            lock.lock()
            state = .finished(result)
            lock.unlock()
        }
        var wasAbandoned: Bool {
            lock.lock(); defer { lock.unlock() }
            if case .abandoned = state { return true }
            return false
        }
        /// A completed mailbox transfers ownership once, even when settlement beats the queued notification.
        func consume() -> TextRasterImage? {
            precondition(group.wait(timeout: .now()) == .success)
            lock.lock(); defer { lock.unlock() }
            switch state {
            case .finished(let result): state = .consumed; return result
            case .queued, .abandoned: state = .consumed; return nil
            case .running: preconditionFailure("Text work completes before consumption")
            case .consumed: preconditionFailure("Text work is consumed once")
            }
        }
        /// Drop a job no worker has begun: true if it will never render.
        func abandon() -> Bool {
            lock.lock()
            let unstarted: Bool
            switch state {
            case .queued: state = .abandoned; unstarted = true
            case .abandoned: unstarted = true
            default: unstarted = false
            }
            lock.unlock()
            if unstarted { operation?.cancel() }
            return unstarted
        }
    }
    private var working: [Work] = []
    let preraster = FillPrerasterStore()
    /// A worker per two cores, from two to four; twice that many jobs in
    /// flight, so a worker finishing one finds the next already queued.
    static let concurrency = max(2, min(4, ProcessInfo.processInfo.activeProcessorCount / 2))
    private static let maxInFlight = concurrency * 2
    static let maximumBytes: CGFloat = 16 * 1024 * 1024
    /// A tall paragraph's band a worker paints ahead of the scroll: room
    /// for two ports at 3x on the iPhone Duo's open display, so the band is
    /// ready before the port leaves the one shown.
    private static let leadBytes: CGFloat = 48 * 1024 * 1024
    /// Every tall paragraph's band, shown or being painted, takes its bytes
    /// beyond `maximumBytes` from this one allowance, so they do not grow
    /// with the number of tall paragraphs near the port: a band left
    /// without any is as tall as the main thread's.
    private static let leadRoom = leadBytes - maximumBytes
    /// The paragraphs that have had a band, weakly.
    private let banded = NSHashTable<NodeView>.weakObjects()
    /// The most text (UTF-16 units) a changed paragraph paints on the main
    /// thread to replace its old words at once: a paragraph's worth. A
    /// longer one, which a short box may clip to a few of its lines, keeps
    /// the worker path, as every line of it is laid out to paint.
    private static let urgentWords = 1_000
    var inFlight: Int { working.count }
    var hasRoom: Bool { working.count < Self.maxInFlight }
    /// A worker's slot freed, whatever became of its pixels: a pass that
    /// found none free can go on, and when no pass waits, a paragraph
    /// whose `display()` the rasterizer refused gets its pass now.
    var slotFreed: (() -> Void)?

    /// Pixels by what they paint. Rows repeat small labels (a reaction's
    /// emoji and count, a relative time), and a list that turns back shows
    /// what it just left: those take the pixels another view already paid
    /// for. Least recently used first, bounded by the bytes each holds (its
    /// pixels or glyph values, and its key's text); only small entries, so
    /// what stays beyond the views that show it is a few megabytes.
    /// Kept by `TextRasterKey.anyRoom`, with the key it was painted for: a
    /// view of another size, or the same view after its padding changed,
    /// takes pixels that serve it (`TextRasterKey.serves`).
    private struct Kept {
        let image: TextRasterImage
        let key: TextRasterKey
        let bytes: Int
        var used: UInt64
    }
    private var kept: [TextRasterKey: Kept] = [:]
    private var keptBytes = 0
    private var keptClock: UInt64 = 0
    private var keptNamespace = 0
    private static let keptLimit = 4 * 1024 * 1024
    private static let keptEntryLimit = 64 * 1024
    private func keptImage(_ key: TextRasterKey, namespace: Int) -> TextRasterImage? {
        if namespace != keptNamespace { kept.removeAll(); keptBytes = 0; keptNamespace = namespace; return nil }
        let any = key.anyRoom
        guard let idx = kept.index(forKey: any) else { return nil }
        let hit = kept.values[idx]
        guard hit.key.serves(key, ink: hit.image.ink, shadows: hit.image.shadows) else { return nil }
        keptClock += 1
        kept.values[idx].used = keptClock
        return hit.image
    }
    func syncKeptNamespace(_ namespace: Int) {
        if namespace != keptNamespace { kept.removeAll(); keptBytes = 0; keptNamespace = namespace }
    }
    func sharedImage(_ image: TextRasterImage?, for key: TextRasterKey, namespace: Int) -> TextRasterImage? {
        // A late worker cannot switch the cache back to an earlier font namespace
        guard key.clip == nil, namespace == keptNamespace else { return image }
        guard let shared = keptImage(key, namespace: namespace) else { return image }
        // A live shared mask wins at publication; otherwise matching glyph values take the worker's mask
        if case .coverage(let prepared)? = image?.content, let drawing = shared.drawing,
           let coverage = prepared.reusing(for: drawing) {
            return shared.replacingInk(with: .coverage(coverage))
        }
        return shared
    }
    func keep(_ image: TextRasterImage?, for key: TextRasterKey, namespace: Int) {
        let any = key.anyRoom
        guard var image, namespace == keptNamespace else { return }
        // Strip only the cache's value copy; the mailbox keeps the mask until a view takes it
        if let drawing = image.drawing { image = image.replacingInk(with: .drawn(drawing)) }
        let ink: Int
        switch image.content {
        case .pixels(let pixels): ink = pixels.bytesPerRow * pixels.height
        case .drawn(let drawing): ink = drawing.bytes
        case .coverage(let coverage): ink = coverage.bytes
        }
        // The key holds the paragraph's text, however little of it shows
        let text = key.spec.runs.reduce(0) { $0 + $1.text.utf8.count }
        let bytes = ink + (image.cast.map { $0.bytesPerRow * $0.height } ?? 0) + text
        guard bytes <= Self.keptEntryLimit else { return }
        // A newer image replaces one that cannot serve its room (a narrower view's, its ink cut)
        if let old = kept[any] {
            guard !old.key.serves(key, ink: old.image.ink, shadows: old.image.shadows) else { return }
            kept.removeValue(forKey: any); keptBytes -= old.bytes
        }
        keptClock += 1
        kept[any] = Kept(image: image, key: key, bytes: bytes, used: keptClock)
        keptBytes += bytes
        guard keptBytes > Self.keptLimit else { return }
        for (key, entry) in kept.sorted(by: { $0.value.used < $1.value.used }) {
            kept.removeValue(forKey: key); keptBytes -= entry.bytes
            if keptBytes <= Self.keptLimit * 3 / 4 { break }
        }
    }

    /// Let go of the pixels no view shows.
    func dropKept() { kept.removeAll(); keptBytes = 0; preraster.invalidate() }

    /// What the paragraph's pixels hold: its words and style, the box they
    /// are laid out in (its width breaks and aligns the lines), the scale,
    /// and where its ink is kept (`TextRasterKey.room`), all in the box's own
    /// space, never where the box is in its view (`NodeView.placeTextRaster`).
    /// The view's bounds are that room, and a tall view's paragraph is
    /// painted in bands of the view's rows.
    /// `urgent`: the band is painted on the main thread now, so it is no
    /// taller than it must be; a worker's band leads the scroll instead.
    private func key(_ node: NodeView, scale displayScale: CGFloat? = nil, urgent: () -> Bool) -> TextRasterKey? {
        let scale = displayScale ?? max(1, node.window?.screen.scale ?? node.traitCollection.displayScale)
        let box = node.paragraphBox(), room = node.textRasterRoom(box)
        let spec = node.paragraphSpec()
        let specHash: Int
        if let cached = node.specs?.cachedHash {
            specHash = cached
        } else {
            var sh = Hasher(); sh.combine(spec); specHash = sh.finalize()
            node.textMore.cachedHash = specHash
        }
        var key = TextRasterKey(spec: spec, size: box.size, box: CGRect(origin: .zero, size: box.size), scale: scale, room: room, specHash: specHash)
        // Whole ordinary paragraphs, viewport bands for tall ones. Never allocate
        // to an unbreakable line's advance; the shared painter clips its ink.
        if room.height > 4096 || room.width * room.height * scale * scale * 4 > Self.maximumBytes {
            // `band` and `keeps` measure from the view's top left.
            let inView = { (r: CGRect) in r.offsetBy(dx: -room.minX, dy: -room.minY) }
            let prepared = node.presenter?.textPreparationRect(node) ?? node.bounds
            // An offscreen tall paragraph past reach has no band to paint yet;
            // submitting a zero-height clip would fail and latch `textRasterFailed`.
            guard !prepared.isEmpty else { return nil }
            let port = prepared.offsetBy(dx: -box.minX, dy: -box.minY)
            let down = node.textMore.bandTravel.follow(port)
            // Kept until the port nears its edge ahead; then a worker paints the next.
            if let old = node.textRasterKey, node.textRasterNamespaceCurrent,
               var clip = old.clip, clip.minY <= port.minY, clip.maxY >= port.maxY,
               TextRasterJob.keeps(inView(clip), port: inView(port), down: down, height: room.height) || urgent() {
                // Its rows, across the view as it is now
                let columns = TextRasterJob.bandColumns(key.spec, width: room.width).offsetBy(dx: room.minX, dy: 0)
                clip.origin.x = columns.minX; clip.size.width = columns.width
                var kept = key
                kept.clip = clip
                if kept == old || node.textRasterServes(kept) { return kept }
            }
            let now = urgent()
            let lead = now ? 0 : max(0, Self.leadRoom - leadTaken(besides: node))
            key.clip = TextRasterJob.band(key.spec, width: room.width, port: inView(port), scale: scale,
                                          maximumBytes: Self.maximumBytes + lead, down: now ? nil : down)
                .offsetBy(dx: room.minX, dy: room.minY)
            banded.add(node)
        }
        return key
    }

    /// The allowance other paragraphs' bands hold, counted as a band is
    /// sized, four bytes a pixel: the pixels each shows, which stay up while
    /// new ones are asked for (`invalidateText` clears the key and keeps
    /// them), and each job still to paint, whatever its paragraph asks for
    /// now (one begun runs to its end). `node`'s own is the band its new one
    /// replaces.
    private func leadTaken(besides node: NodeView) -> CGFloat {
        func beyond(_ width: CGFloat, _ height: CGFloat, _ scale: CGFloat) -> CGFloat {
            max(0, width * height * scale * scale * 4 - Self.maximumBytes)
        }
        let shown = banded.allObjects.reduce(0) { taken, other in
            guard other !== node, other.textRaster != nil else { return taken }
            return taken + beyond(other.textRasterFrame.width, other.textRasterFrame.height, other.textRasterScale)
        }
        return working.reduce(shown) { taken, work in
            guard work.node !== node, !work.wasAbandoned, let clip = work.key.clip else { return taken }
            return taken + beyond(clip.width, clip.height, work.key.scale)
        }
    }

    func begin(_ node: NodeView, key: TextRasterKey, namespace: Int) {
        node.textRasterFailed = false
        node.textRasterKey = key
        node.textRasterNamespace = namespace
        node.textRasterReady = false
    }
    func abandonPendingWork(_ pending: AnyObject?) {
        if let work = pending as? Work { _ = work.abandon() }
    }

    /// Pixels for `node`'s paragraph. `urgent`: what shows has none, so they
    /// are painted now — taken from its worker if that has finished or is
    /// running, else rendered here. `now`: what shows is stale, and is
    /// painted now too (a presented colour). Otherwise a worker job at
    /// `priority`, if there is room for one (false when there is not).
    /// `urgent` and what shows are asked only of a paragraph whose pixels
    /// are not already its words', and `urgent` also of a tall one whose
    /// port nears its band's edge (`key`): they walk its clipping ancestors,
    /// and a batch's display pass asks again of every paragraph it gave new
    /// words.
    @discardableResult
    func ensure(_ node: NodeView, urgent isUrgent: @autoclosure () -> Bool, now: Bool = false, priority: Operation.QueuePriority = .normal, scale displayScale: CGFloat? = nil) -> Bool {
        guard node.canRasterText, let engine = node.text else { return true }
        let namespace = engine.namespace
        let resolvedScale = displayScale ?? max(1, node.window?.screen.scale ?? node.traitCollection.displayScale)
        if let existing = node.textRasterKey, existing.clip == nil,
           existing.scale == resolvedScale, node.textRasterNamespace == namespace,
           let specKey = node.cachedTextSpecKey, specKey.theme == ThemeRoles.generation, specKey.system == SystemColor.generation {
            let box = node.paragraphBox()
            if existing.size == box.size, existing.room == node.textRasterRoom(box),
               (node.textRasterReady || (!now && !isUrgent())) {
                return true
            }
        }
        // Asked once, and only when needed: it walks the clipping ancestors.
        lazy var urgent = isUrgent()
        guard let key = key(node, scale: resolvedScale, urgent: { urgent }) else { return true }
        // Pixels that hold what `key`'s would are its own (`TextRasterKey.serves`).
        if node.textRasterKey != key, node.textRasterServes(key) { node.adoptTextRaster(key) }
        if node.textRasterKey == key && node.textRasterNamespace == namespace && node.textRasterReady { return true }
        let missingPixels = !urgent ? false : (node.textRaster == nil || now || node.specs?.paintedNamespace != namespace || {
            let otherLayout = key.clip == nil
                && (node.textRasterSpec != key.spec || abs((node.specs?.paintedSize.width ?? 0) - key.box.width) > 0.5)
                && key.spec.shadow == nil && !key.spec.runs.contains { $0.shadow != nil }
                && key.spec.runs.reduce(0) { $0 + $1.text.utf16.count } <= Self.urgentWords
            if otherLayout { return true }
            let visible = node.presenter?.textUrgentRect(node) ?? .zero
            return !node.textRasterFrame.contains(visible)
        }())
        if node.textRasterKey == key && node.textRasterNamespace == namespace && (node.textRasterReady || !missingPixels) { return true }
        let firstPixels = missingPixels
        let pending = working.last { $0.node === node }
        let kept = key.clip == nil ? keptImage(key, namespace: namespace) : nil
        if let image = kept, image.drawing == nil || MainActor.assumeIsolated({ image.drawing?.liveCoverage != nil }) {
            if let pending { _ = pending.abandon() }
            begin(node, key: key, namespace: namespace)
            node.showTextRaster(image, for: key)
            return true
        }
        if key.clip == nil, consumePreraster(node, key: key, namespace: namespace, firstPixels: firstPixels, priority: priority, pending: pending) {
            return true
        }
        if let image = kept {
            if let pending { _ = pending.abandon() }
            begin(node, key: key, namespace: namespace)
            if firstPixels, urgentBatch != nil, let drawing = image.drawing, MainActor.assumeIsolated({ drawing.liveCoverage == nil }) {
                urgentBatch?.append(UrgentPaint(node: node, key: key, job: nil, cachedImage: image, reusedLines: nil, namespace: namespace))
                return true
            }
            node.showTextRaster(image, for: key)
            return true
        }
        // A finished worker for this key shows only if the node still asks
        // for it: the key a batch's change cleared is asked for again first.
        // One shaped in another namespace (`TextNamespace`) is not waited for.
        if firstPixels, let pending, pending.key == key, pending.namespace == namespace {
            begin(node, key: key, namespace: namespace)
            if take(pending), node.textRasterReady { return true }
        }
        guard firstPixels || hasRoom else { return false }
        guard let built = jobWithLines(node, key: key, engine: engine) else { return true }
        let job = built.job
        // A job for the paragraph's previous text or box paints nothing now.
        if let pending { _ = pending.abandon() }
        begin(node, key: key, namespace: namespace)
        if firstPixels, urgentBatch != nil {
            urgentBatch?.append(UrgentPaint(node: node, key: key, job: job, cachedImage: nil, reusedLines: built.lines, namespace: namespace))
        } else if firstPixels {
            let signpostsOn = Presenter.signpostLog.signpostsEnabled
            let post = signpostsOn ? Presenter.signposts.beginInterval("text-raster-urgent") : nil
            let phase = HostPhases.shared.begin(.text)
            defer { HostPhases.shared.end(phase) }
            let image = job.renderDiagnosed(node: node.id, lines: built.lines)
            #if DEBUG
            preraster.recordUrgentMainRaster()
            #endif
            node.showTextRaster(image, for: key)
            if key.clip == nil { keep(image, for: key, namespace: namespace) }
            if let post { Presenter.signposts.endInterval("text-raster-urgent", post) }
        } else {
            #if DEBUG
            preraster.recordWorkerRaster()
            #endif
            let work = Work(node, key: key, namespace: namespace)
            working.append(work)
            work.group.notify(queue: .main) { [weak self] in self?.publish(work) }
            let operation = BlockOperation {
                work.perform {
                    let post = Presenter.signpostLog.signpostsEnabled ? Presenter.signposts.beginInterval("text-raster-worker") : nil
                    defer { if let post { Presenter.signposts.endInterval("text-raster-worker", post) } }
                    return job.renderPrepared(node: work.diagnosticNode)
                }
            }
            operation.queuePriority = priority
            // Also when abandoned unstarted: the mailbox always closes.
            operation.completionBlock = { work.group.leave() }
            work.operation = operation
            RegionTextExecutor.queue.addOperation(operation)
        }
        return true
    }
    static let emptyAttributed = NSAttributedString()

    /// The job that paints `key`'s pixels of `node`'s paragraph. For a band,
    /// it lays out only the band's lines: laying out all of a long paragraph's
    /// lines would make each band cost as much as the whole paragraph.
    func job(_ node: NodeView, key: TextRasterKey, engine: TextEngine) -> TextRasterJob? {
        jobWithLines(node, key: key, engine: engine)?.job
    }

    private func jobWithLines(_ node: NodeView, key: TextRasterKey, engine: TextEngine) -> (job: TextRasterJob, lines: [CTLine]?)? {
        let layout = engine.measuredLayout(key.spec, width: key.box.width)
        let paragraph = layout.lines == nil ? node.paragraphLayout() : nil
        guard let geometry = layout.lines ?? paragraph.map(LineGeometry.init) else { return nil }
        let glyphs = layout.glyphs
        let justifies = key.spec.align == 3
        let shadow = key.spec.hdrShadow.map(TextRunShadow.init)
        let measuredColor = TextEngine.color(key.spec.color).cgColor
        // Skip building and copying NSAttributedString and LineInsets when render() takes the MeasuredGlyphs fast path
        let fastGlyphs = glyphs.map { TextRasterJob.canUseMeasuredGlyphs($0, color: measuredColor) } == true
            && !key.spec.ellipsis && geometry.clamped == nil && !justifies && shadow == nil
        let copiedSource: NSAttributedString
        let insets: LineInsets
        if fastGlyphs {
            copiedSource = Self.emptyAttributed
            insets = LineInsets()
        } else {
            let source = paragraph?.shape?.attributed ?? engine.attributed(key.spec)
            copiedSource = source.copy() as! NSAttributedString
            insets = paragraph?.insets ?? LineInsets(key.spec, source: source)
        }
        // The measured glyphs' fast path pairs each of its lines with a baseline, so it takes them all
        let lines = fastGlyphs ? (geometry.ranges, geometry.baselines) : Self.lines(geometry, in: key)
        let reused: [CTLine]? = !fastGlyphs && key.clip == nil && geometry.clamped == nil && !justifies
            ? paragraph?.lines : nil
        let built = TextRasterJob(source: copiedSource, ranges: lines.0, baselines: lines.1,
            flush: key.spec.align == 1 ? 0.5 : key.spec.align == 2 ? 1 : 0, whiteSpace: key.spec.whiteSpace, justifies: justifies, insets: insets,
            box: key.box, size: key.size, scale: key.scale, clip: key.clip, room: key.room,
            ellipsis: key.spec.ellipsis, crop: true, clamped: geometry.clamped, shadow: shadow,
            antialiased: key.spec.antialiased,
            measuredGlyphs: fastGlyphs ? glyphs : nil,
            measuredColor: measuredColor)
        return (built, reused)
    }

    /// A band's lines: those whose baselines lie within reach of its rows.
    /// The reach adds the ink a job keeps past its box (`maxInkOverflow`), the
    /// largest step between baselines (a line with an inline image), four
    /// times the largest font size (a glyph whose ink reaches past its line)
    /// and how far the shadows in its pixels are cast up and down
    /// (`Spec.shadowRows`), however far that is.
    static func lines(_ geometry: LineGeometry, in key: TextRasterKey) -> ([CFRange], [CGFloat]) {
        let baselines = geometry.baselines
        guard let clip = key.clip, geometry.clamped == nil, baselines.count == geometry.ranges.count, baselines.count > 1 else {
            return (geometry.ranges, baselines)
        }
        var gap: CGFloat = 0
        for i in 1..<baselines.count { gap = max(gap, baselines[i] - baselines[i - 1]) }
        let size = key.spec.runs.map(\.size).max() ?? 0
        // A line above the band reaches it with a shadow cast down, one below with a shadow cast up.
        let reach = TextRasterJob.maxInkOverflow + gap + 4 * size, shadows = key.spec.shadowRows
        let low = clip.minY - reach - shadows.down, high = clip.maxY + reach + shadows.up
        guard let first = baselines.firstIndex(where: { $0 >= low }) else { return ([], []) }
        let end = baselines[first...].firstIndex(where: { $0 > high }) ?? baselines.count
        return (Array(geometry.ranges[first..<end]), Array(baselines[first..<end]))
    }

    private struct UrgentPaint {
        let node: NodeView
        let key: TextRasterKey
        let job: TextRasterJob?
        let cachedImage: TextRasterImage?
        let reusedLines: [CTLine]?
        let namespace: Int
        var diagnosticNode: UInt32 { node.id }
    }
    /// The paragraphs `ensureUrgent` prepares together, while it runs.
    private var urgentBatch: [UrgentPaint]?

    /// Start urgent preparation serially to avoid dispatch overhead on single-label batches.
    private static let urgentAlone: CFTimeInterval = 0.0003

    /// `ensure(urgent: true)` for each of `nodes`. Prepare results in turn
    /// for `urgentAlone`, then the rest at once, the main thread among the
    /// workers. Glyph plans defer painting until main-thread publication,
    /// after reuse is checked; pixel jobs paint during preparation. This
    /// threshold bounds serial preparation, not publication.
    func ensureUrgent(_ nodes: [NodeView], now: Bool = false) {
        urgentBatch = []
        for node in nodes { ensure(node, urgent: true, now: now) }
        let batch = urgentBatch ?? []
        urgentBatch = nil
        guard !batch.isEmpty else { return }
        let post = Presenter.signpostLog.signpostsEnabled ? Presenter.signposts.beginInterval("text-raster-urgent") : nil
        let phase = HostPhases.shared.begin(.text)
        defer {
            if let post { Presenter.signposts.endInterval("text-raster-urgent", post) }
            HostPhases.shared.end(phase)
        }
        // Deduplicate identical keys within the batch so repeated labels render once.
        var leader: [TextRasterKey: Int] = [:]
        var unique: [Int] = []
        var sourceOf = [Int](repeating: -1, count: batch.count)
        for i in batch.indices {
            if batch[i].key.clip == nil {
                if let first = leader[batch[i].key], batch[first].namespace == batch[i].namespace {
                    sourceOf[i] = first
                    continue
                }
                leader[batch[i].key] = i
            }
            unique.append(i)
        }
        func renderCachedCoverage(_ image: TextRasterImage, node: UInt32) -> TextRasterImage {
            guard let drawing = image.drawing else { return image }
            #if DEBUG
            self.preraster.recordUrgentCoveragePaint()
            #endif
            let paint = TextRenderMetrics.shared.begin()
            let coverage = drawing.coverage()
            TextRenderMetrics.shared.end(paint, kind: .coveragePaint, node: node,
                width: drawing.pixelWidth, height: drawing.pixelHeight, bytes: coverage?.bytes ?? 0)
            return coverage.map { image.replacingInk(with: .coverage($0)) } ?? image
        }
        var images = [TextRasterImage?](repeating: nil, count: batch.count)
        images.withUnsafeMutableBufferPointer { slots in
            let start = CACurrentMediaTime()
            var next = 0
            while next < unique.count && (next == 0 || CACurrentMediaTime() - start < Self.urgentAlone) {
                let idx = unique[next]
                if let job = batch[idx].job {
                    #if DEBUG
                    self.preraster.recordUrgentMainRaster()
                    #endif
                    slots[idx] = job.renderDiagnosed(node: batch[idx].diagnosticNode, lines: batch[idx].reusedLines)
                } else if let cached = batch[idx].cachedImage {
                    slots[idx] = renderCachedCoverage(cached, node: batch[idx].diagnosticNode)
                }
                next += 1
            }
            let first = next
            guard first < unique.count else { return }
            let remaining = Array(unique[first...])
            let identifiers = remaining.map { batch[$0].diagnosticNode }
            DispatchQueue.concurrentPerform(iterations: remaining.count) {
                let idx = remaining[$0]
                if let job = batch[idx].job {
                    #if DEBUG
                    self.preraster.recordUrgentMainRaster()
                    #endif
                    slots[idx] = job.renderPrepared(node: identifiers[$0])
                } else if let cached = batch[idx].cachedImage {
                    slots[idx] = renderCachedCoverage(cached, node: identifiers[$0])
                }
            }
        }
        let publishAll = {
            for i in batch.indices {
                let paint = batch[i]
                if sourceOf[i] >= 0, let image = self.keptImage(paint.key, namespace: paint.namespace) {
                    paint.node.showTextRaster(image, for: paint.key)
                    continue
                }
                let rendered = images[i] ?? (sourceOf[i] >= 0 ? images[sourceOf[i]] : nil)
                if paint.job == nil {
                    paint.node.showTextRaster(rendered, for: paint.key)
                } else {
                    self.publishUrgent(paint, image: rendered)
                }
            }
        }
        if !Presenter.animationMayBeOpen { Presenter.withoutAnimation(publishAll) } else { publishAll() }
    }

    private func publishUrgent(_ paint: UrgentPaint, image rendered: TextRasterImage?) {
        let image = sharedImage(rendered, for: paint.key, namespace: paint.namespace)
        paint.node.showTextRaster(image, for: paint.key)
        if paint.key.clip == nil { keep(image, for: paint.key, namespace: paint.namespace) }
    }

    /// A worker's pixels for what shows now: its finished result, or the
    /// running one waited for (it has the paragraph partly painted; the main
    /// thread would start over). False when it has not begun: it is dropped
    /// and the caller paints.
    private func take(_ work: Work) -> Bool {
        guard !work.wasAbandoned else { return false }
        if work.group.wait(timeout: .now()) != .success {
            if work.abandon() { return false }
            let post = Presenter.signpostLog.signpostsEnabled ? Presenter.signposts.beginInterval("text-raster-wait") : nil
            let diagnostic = TextRenderMetrics.shared.begin()
            let done = work.group.wait(timeout: .now() + .milliseconds(8)) == .success
            TextRenderMetrics.shared.end(diagnostic, kind: .workerWait, node: work.diagnosticNode, detail: done ? 1 : 0)
            if let post { Presenter.signposts.endInterval("text-raster-wait", post) }
            guard done else { return false }
        }
        publish(work)
        return true
    }
    private func publish(_ work: Work) {
        guard let index = working.firstIndex(where: { $0 === work }) else { return }
        // Only a completed worker's mailbox is read, including by agent settlement.
        guard work.group.wait(timeout: .now()) == .success else { return }
        working.remove(at: index)
        defer { slotFreed?() }
        // Dropped unstarted: no pixels, and no failure either.
        guard !work.wasAbandoned else { return }
        let image = sharedImage(work.consume(), for: work.key, namespace: work.namespace)
        if work.key.clip == nil { keep(image, for: work.key, namespace: work.namespace) }
        guard let node = work.node, node.incarnation == work.incarnation else { return }
        // Glyphs shaped in another engine or font catalog never show: the
        // node asks again if this job is still its pending request.
        guard node.text?.namespace == work.namespace else {
            if node.textRasterKey == work.key, node.textRasterNamespace == work.namespace, !node.textRasterReady {
                node.invalidateText()
            }
            return
        }
        guard node.textRasterNamespace == work.namespace else { return }
        node.showTextRaster(image, for: work.key)
    }
    /// Jobs whose paragraph left, or whose text or box changed since, or
    /// that the list has already carried past (`passed`), and that no worker
    /// has begun, are dropped: their pixels would never show.
    func abandonStale(passed: (NodeView) -> Bool) {
        for work in working {
            guard let node = work.node, node.textRasterKey == work.key, node.textRasterNamespace == work.namespace else {
                _ = work.abandon(); continue
            }
            // A passed paragraph owes a job again if the list comes back.
            if passed(node), work.abandon() { node.textRasterKey = nil }
        }
        preraster.detachStaleWaiters(passed: passed)
    }

    /// A synchronous agent screenshot must observe the requested appearance,
    /// not a previous accepted raster. Rendering stays on the workers; their
    /// mailboxes can be published here without draining the main queue reentrantly.
    func settleVisible(_ nodes: [NodeView]) {
        let deadline = CACurrentMediaTime() + 1
        repeat {
            for node in nodes where node.canRasterText { ensure(node, urgent: false) }
            let batch = working
            let waitedPreraster = settlePrerasterWaiters(deadline: deadline)
            guard !batch.isEmpty || waitedPreraster else { return }
            for work in batch {
                let left = max(0, deadline - CACurrentMediaTime())
                if work.group.wait(timeout: .now() + left) == .success { publish(work) }
            }
            if nodes.allSatisfy({ !$0.canRasterText || ($0.textRasterReady && $0.textRasterKey != nil && $0.textRasterNamespaceCurrent) }) { return }
        } while CACurrentMediaTime() < deadline
    }

}

extension NodeView {
    /// Keep UIKit-owned paragraph coverage (e.g. vibrancy) below authored children and return it.
    func textViewBelowChildren(in container: UIView) -> UIView? {
        guard let text = textView else { return nil }
        if text.superview === container, container.subviews.first !== text {
            container.sendSubviewToBack(text)
            if container === self { insertBoxSublayer(text.layer) }
        }
        return text
    }
    /// Keep bare paragraph ink below authored children after child subviews are placed.
    func orderBareTextBelowChildren(in container: UIView) {
        guard textView == nil, let ink = textRasterLayer, ink.superlayer === container.layer else { return }
        if container === self { insertBoxSublayer(ink) } else { container.layer.insertSublayer(ink, at: 0) }
    }
    /// Moving an ancestor under a canvas changes how every paragraph beneath it paints.
    static func textRasterAncestryChanged(_ root: UIView) {
        guard hasCanvasOverlays else { return }
        visitParagraphs(in: [root]) { node in node.presenter?.noteOwedText(node) }
    }
    var canRasterText: Bool { !Capture.capturing && usesTextRaster }
    /// A capture draws directly for its duration; it does not change what the next frame owes.
    var usesTextRaster: Bool { rastersText && !usesNumerals }
    /// What a paragraph's raster needs of its structure, whether or not its
    /// numerals roll instead.
    private var rastersText: Bool {
        if textRasterFailed && textRasterKey != nil && textRasterNamespaceCurrent { return false }
        // `text-overflow: ellipsis` truncates in the raster job, as `draw(_:)`
        // does (LLP 1053 G5): a label stretched across a row rasters its text,
        // not a backing store of the row's width. A `line-clamp`'s last line
        // is made again from the range it broke at (`LineGeometry.clamped`).
        guard isParagraph && flowShapes.isEmpty && columnRecord == nil && window != nil && backgroundClip != "text"
            && bounds.width > 0 && bounds.height > 0 else { return false }
        return canvasAbove == nil && !paintsVisibleInlineRun
    }
    /// A rolling paragraph is drawn again when it changes: its new text
    /// may move it between the capability and the raster (`Presenter.touched`).
    var hasContentTransition: Bool { (style["content_transition"]?.string ?? "none") != "none" }
    /// LLP 1077 D15: the paragraph's numerals roll per glyph, drawn by the
    /// Numerals capability (SwiftUI's `Text`) rather than as a raster
    /// (`NumeralLink`), when that draws what Exact's painter would:
    /// - its structure is one a raster could hold (`rastersText`);
    /// - its layout is one whole line of text, uncut by `text-overflow` or
    ///   `line-clamp`, with no image in it (LLP 1011.002) and no white space
    ///   it keeps (`white-space: pre`, `pre-wrap`, or at its end), which
    ///   `Text` places otherwise, and what is painted, the glyphs and the
    ///   runs' backgrounds on the painted baseline, lies within the box;
    /// - its paint is what `Text` draws from an attributed string (font,
    ///   colour, kerning, underline, line-through) and the backgrounds
    ///   `showNumerals` paints: no shadow, stroke or inline opacity group, nothing hidden.
    /// Any other paragraph is drawn as any other; where it rasters, the
    /// raster rolls whole.
    var rollsNumerals: Bool { !Capture.capturing && usesNumerals }
    private var usesNumerals: Bool {
        guard NumeralLink.installed != nil, hasContentTransition, rastersText, !cssVisibilityHidden else { return false }
        let spec = paragraphSpec()
        guard spec.shadow == nil, !spec.runs.contains(where: { $0.box != nil || $0.hidden || $0.stroke != nil || $0.shadow != nil || !$0.opacity.isEmpty }),
              let p = paragraphLayout(), p.lines.count <= 1 else { return false }
        guard let first = p.lines.first else { return true }
        let box = paragraphBox()
        let line = spec.ellipsis ? p.ellipsized(0, spec: spec, width: box.width) : first
        guard line === first, p.clampedRange == nil, !spec.preserves, CTLineGetTrailingWhitespaceWidth(first) == 0 else { return false }
        // The line's ink, where `TextEngine.draw` puts it: the raster keeps
        // ink past the box, this view's own drawing does not.
        let scale = max(1, window?.screen.scale ?? traitCollection.displayScale)
        let x = box.minX + p.origin(0, align: spec.align, width: box.width)
        let baseline = TextEngine.paintedLine(p.baselines[0], top: box.minY, scale: scale, lineScale: p.lineScale)
        let glyphs = CTLineGetBoundsWithOptions(first, .useGlyphPathBounds)
        var ink = glyphs.isEmpty ? CGRect.null : CGRect(x: x + glyphs.minX, y: baseline - glyphs.maxY, width: glyphs.width, height: glyphs.height)
        for fill in TextLinePaint.backgrounds(first, at: CGPoint(x: x, y: baseline)) { ink = ink.union(fill.rect) }
        return ink.isNull || bounds.contains(ink)
    }
    /// The paragraph as the Numerals capability draws it: its line at the
    /// line's place and baseline, on the display's pixel grid as the raster
    /// is. Its box is where `textPlace` puts the raster's, and its view
    /// starts on the device pixel at or before the line's start: SwiftUI
    /// rounds its text to device pixels only within its own view, so a view
    /// that starts between two leaves the glyphs there. The line starts the
    /// rest of the way into the view (`lead`), which puts each glyph on the
    /// fraction of a pixel the raster paints it on, from the line's first to
    /// its last. The capability leads a line from its text's start. In a
    /// right-to-left paragraph that is the line's left only where every run
    /// reads left to right, in the order written; any other line there is
    /// not led, and only its left is on the raster's pixel. SwiftUI's `Text`
    /// reads no inline box's background, so those are painted here, under
    /// it, for the text as it now reads; they do not roll.
    func showNumerals(_ ctx: CGContext) {
        guard let engine = text, let capability = NumeralLink.installed else { return }
        dropTextRaster()
        let spec = paragraphSpec(), mode = style["content_transition"]?.string ?? "numeric"
        let shown = engine.attributed(spec)
        guard let p = paragraphLayout(), let line = p.lines.first else {
            return capability.show(self, attributed: shown, box: contentBox(), baseline: nil, lead: nil, align: spec.align, mode: mode)
        }
        // The display's scale, not `ctx`'s: a picture of this layer at another scale draws it too.
        let scale = max(1, window?.screen.scale ?? traitCollection.displayScale)
        let box = CGRect(origin: textPlace(scale: scale), size: paragraphBox().size)
        TextEngine.draw(p, spec: spec, in: box, context: ctx, pass: .backgrounds)
        let baseline = TextEngine.paintedLine(p.baselines[0], top: box.minY, scale: scale, lineScale: p.lineScale)
        let width = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
        let origin = p.origin(0, align: spec.align, width: box.width), start = (origin * scale).rounded(.down) / scale
        let rightToLeft = shown.length > 0 && (shown.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle)?.baseWritingDirection == .rightToLeft
        let runs = CTLineGetGlyphRuns(line) as! [CTRun]
        let led = !rightToLeft || !runs.contains { CTRunGetStatus($0).contains(.rightToLeft) }
            && zip(runs, runs.dropFirst()).allSatisfy { CTRunGetStringRange($0).location < CTRunGetStringRange($1).location }
        let lead = led ? max(0, origin - start) : nil
        let lineBox = CGRect(x: box.minX + start, y: box.minY, width: max(1, width), height: max(1, p.height, baseline - box.minY))
        capability.show(self, attributed: shown, box: lineBox, baseline: baseline - box.minY, lead: lead, align: spec.align, mode: mode)
    }
    /// The whole paragraph's pixels are up for its current text and box: a
    /// refresh has nothing to do for it until a change clears its key
    /// (`invalidateText`, `textRasterGeometryChanged`, `dropTextRaster`).
    var textRasterSettled: Bool { textRasterReady && textRasterWhole }
    func textRasterGeometryChanged() {
        guard isParagraph || textRaster != nil || textRasterLayer != nil || textRasterKey != nil else { return }
        // Laid out to nothing (a text that became a collapsed space, as
        // stopwatch's status line did on Reset, LLP 1116.005 D4), it paints
        // nothing. Neither the pump nor UIKit's `draw(_:)`, which lets go of
        // a raster that no longer applies, visits an empty box: the old ink
        // goes here, or it stays on screen beside the text that replaced it.
        if bounds.isEmpty {
            if textRaster != nil || textRasterLayer != nil { dropTextRaster() }
            return
        }
        // A box that moves keeps its pixels, which move with it; only one of
        // another size, or whose pixels the view's new bounds cut otherwise
        // (`TextRasterKey.serves`), is painted again.
        placeTextRaster()
        let box = paragraphBox()
        if var key = textRasterKey, key.size == box.size {
            let room = textRasterRoom(box)
            if key.room == room { return }
            key.room = room
            if textRasterServes(key) { adoptTextRaster(key); return }
        }
        textRasterKey = nil
        presenter?.requestTextPublication()
    }
    /// The view's bounds in its text's box's space: where the paragraph's
    /// ink is kept (`TextRasterKey.room`).
    func textRasterRoom(_ box: CGRect) -> CGRect { bounds.offsetBy(dx: -box.minX, dy: -box.minY) }
    /// Whether the pixels shown cover `visible` at the current layout width.
    /// Ones painted in another text namespace (`TextNamespace`) or at another
    /// box width may show lines wrapped differently than what is laid out now.
    func textRasterCovers(_ visible: CGRect) -> Bool {
        textRaster != nil && specs?.paintedNamespace == text?.namespace
            && abs((specs?.paintedSize.width ?? 0) - paragraphBox().width) <= 0.5
            && textRasterFrame.contains(visible)
    }
    /// Whether the pixels shown are exactly `key`'s (`TextRasterKey.serves`).
    func textRasterServes(_ key: TextRasterKey) -> Bool {
        guard textRasterReady, let shown = textRasterKey, textRasterNamespaceCurrent else { return false }
        return shown.serves(key, ink: textMore.rasterInk.ink, shadows: textMore.rasterInk.shadows)
    }
    /// Takes `key` for the pixels shown, which serve it: they answer for its
    /// room too (`placeTextRaster`).
    func adoptTextRaster(_ key: TextRasterKey) {
        textRasterKey = key
        textMore.rasterRoom = key.room ?? key.box
        placeTextRaster()
    }
    func showTextRaster(_ result: TextRasterImage?, for key: TextRasterKey) {
        guard presenter?.views[id] === self, textRasterKey == key, !textRasterReady else { return }
        guard let result else {
            let namespace = textRasterNamespace
            dropTextRaster()
            textRasterKey = key; textRasterNamespace = namespace; textRasterFailed = true
            // Retrying display through UIKit supplies the allocation fallback.
            setNeedsDisplay()
            return
        }
        let diagnostic = TextRenderMetrics.shared.begin()
        let coverage: TextCoverage?
        var reusedCoverage = false
        if let drawing = result.drawing {
            if let held = drawing.liveCoverage {
                coverage = held
                reusedCoverage = true
            } else if let old = textRasterLayer as? CoverageLayer,
               let held = old.coverage?.reusing(for: drawing) {
                coverage = held
                reusedCoverage = true
            } else if case .coverage(let prepared) = result.content {
                coverage = prepared
            } else {
                let paint = TextRenderMetrics.shared.begin(), phase = HostPhases.shared.begin(.text)
                coverage = drawing.coverage()
                HostPhases.shared.end(phase)
                TextRenderMetrics.shared.end(paint, kind: .coveragePaint, node: id,
                    width: drawing.pixelWidth, height: drawing.pixelHeight, bytes: coverage?.bytes ?? 0)
                #if DEBUG
                presenter?.textRasters.preraster.recordUrgentCoveragePaint()
                #endif
            }
            guard coverage != nil else { showTextRaster(nil, for: key); return }
            assert(coverage?.drawing === drawing)
            drawing.liveCoverage = coverage
        } else if case .coverage(let held) = result.content { coverage = held }
        else { coverage = nil }
        textRaster = result.drawing.map(TextInk.drawn) ?? result.content
        let shownSpec = textRasterSpec
        textRasterScale = key.scale; textRasterSpec = key.spec; textMore.paintedNamespace = textRasterNamespace
        textMore.inkFrame = result.frame
        textMore.rasterCovered = result.covered; textMore.rasterBand = key.clip != nil; textMore.rasterInk = (result.ink, result.shadows)
        textMore.rasterRoom = key.room ?? key.box
        textMore.paintedSize = key.box.size
        textRasterReady = true; textRasterFailed = false
        if drewFallbackText {
            drewFallbackText = false
            setNeedsDisplay()
        }
        let previousInk = textRasterLayer
        let changesFormat = (coverage != nil) != (previousInk is CoverageLayer)
        let reusableInk = changesFormat ? nil : previousInk
        // Place reusable ink first because it can create the resizing box
        if let reusableInk { hostText(reusableInk) }
        let sameWords = textBoxLayer?.isResizingOrDissolving == true && shownSpec.map { $0.sameWords(as: key.spec) } == true
        let outgoingInk: CoverageLayer?
        if sameWords, let shownCoverage = previousInk as? CoverageLayer,
           textBoxLayer?.canDissolveFromInk(shownCoverage) == true {
            outgoingInk = shownCoverage
        } else {
            outgoingInk = nil
        }
        if changesFormat, let previousInk, outgoingInk == nil {
            previousInk.dropTextCast()
            (previousInk as? CoverageLayer)?.clear()
            previousInk.removeFromSuperlayer()
            textRasterLayer = nil
            if coverage != nil, let box = textBoxLayer, !box.isResizingOrDissolving,
               (style["content_transition"]?.string ?? "none") == "none" {
                removeTextBox()
            }
        }
        let ink: CALayer
        if let reusableInk, outgoingInk == nil {
            ink = reusableInk
        } else {
            ink = coverage != nil ? CoverageLayer() : InkLayer()
            hostText(ink)
        }
        // `placeTextRaster` places bare ink and updates the clip for a boxed
        // raster. A boxed raster's local frame changes with its ink and cast.
        let needsFrame = textBoxLayer != nil && ink.frame != result.frame
        if needsFrame || ink.contentsScale != key.scale {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            if needsFrame { ink.frame = result.frame }
            ink.contentsScale = key.scale
            CATransaction.commit()
        }
        let hadShadow = ink.shadowOpacity != 0
        let layerShadow = key.spec.hdrShadow == nil ? key.spec.shadow : nil
        let roll = NumeralRoll.roll(ink, node: self)
        let publishInk = {
            if let coverage, let ink = ink as? CoverageLayer {
                ink.show(coverage)
            } else if case .pixels(let pixels) = result.content { ink.contents = pixels }
        }
        if Presenter.animationMayBeOpen { UIView.performWithoutAnimation(publishInk) } else { publishInk() }
        if hadShadow || layerShadow != nil { TextShadowLayer.apply(layerShadow, to: ink) }
        let hadCast = ink.textCast != nil
        let limit = style["dynamic_range_limit"]?.string
        if reusableInk == nil || outgoingInk != nil || result.headroom > 0 || specs?.hasStoredTextHeadroom == true || hadShadow || ink.shadowOpacity != 0 || hadCast || limit != nil {
            ink.applyTextRange(headroom: result.headroom, limit: limit, skipZeroKVC: specs?.hasStoredTextHeadroom != true)
            if result.headroom > 0 || specs?.hasStoredTextHeadroom == true { textMore.hasStoredTextHeadroom = result.headroom > 0 }
        }
        if result.cast != nil || hadCast {
            ink.applyTextCast(result.cast, headroom: result.castHeadroom, limit: limit, rolling: roll)
        }
        textRasterLayer = ink
        // After the box is placed, so that a resize this paint starts is on it.
        // A numeral roll still running is the change shown, not a fade.
        let rolling = ink.animation(forKey: kCATransition) != nil
        textBoxLayer?.showNewPixels(sameWords: !rolling && sameWords, outgoingInk: outgoingInk)
        presenter?.boxFilters?.changed(self)
        switch result.content {
        case .pixels(let pixels):
            TextRenderMetrics.shared.end(diagnostic, kind: .publishPixels, node: id, width: pixels.width, height: pixels.height,
                bytes: pixels.bytesPerRow * pixels.height, detail: Int(result.diagnosticFallback))
        case .drawn, .coverage:
            TextRenderMetrics.shared.end(diagnostic, kind: .publishSingleColor, node: id,
                width: coverage?.mask.width ?? 0, height: coverage?.mask.height ?? 0, bytes: coverage?.bytes ?? 0, detail: reusedCoverage ? 1 : 0)
        }
    }
    /// Release a raster still off-window a turn after any within-batch move; the next display
    /// repaints it when the view returns.
    func dropTextRasterOffWindow() {
        guard window == nil, textRaster != nil else { return }
        dropTextRaster()
        layer.setNeedsDisplay()
    }

    func dropTextRaster() {
        textRasterLayer?.dropTextCast()
        (textRasterLayer as? CoverageLayer)?.clear()
        textRasterLayer?.removeFromSuperlayer()
        textRasterLayer = nil
        removeTextBox()
        specs?.hasNumeralRoll = false; specs?.hasStoredTextHeadroom = false; specs?.paintedNamespace = nil
        textRaster = nil; textRasterKey = nil; textRasterReady = false; textRasterFailed = false; textRasterSpec = nil
    }

    /// Only row recycling keeps the empty text hierarchy; eviction and off-window release still drop it.
    func parkTextRaster() {
        guard let ink = textRasterLayer else { return dropTextRaster() }
        let coverageLayer = ink as? CoverageLayer
        let recycledBox = coverageLayer == nil && ink is InkLayer && textBoxLayer != nil && specs?.rasterView != nil
        guard coverageLayer != nil || recycledBox else { return dropTextRaster() }
        let boxNeedsMount = specs?.rasterView != nil
            && specs?.rasterView?.superview !== (clipBox ?? self)
            && specs?.rasterView?.superview !== vibrancyView?.contentView
        let hadShadow = ink.shadowOpacity != 0 || ink.shadowPath != nil
        let hadCast = ink.textCast != nil
        let needsTransaction = ink.animationKeys() != nil || hadShadow
            || boxNeedsMount || (recycledBox && ink.contents != nil)
        if needsTransaction {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
        }
        textBoxLayer?.reset()
        if ink.animationKeys() != nil { ink.removeAllAnimations() }
        NumeralRoll.forget(ink, node: self)
        ink.dropTextCast()
        if hadShadow { TextShadowLayer.apply(nil, to: ink) }
        if specs?.hasStoredTextHeadroom == true || hadShadow || hadCast {
            ink.applyTextRange(headroom: 0, limit: nil, skipZeroKVC: specs?.hasStoredTextHeadroom != true)
            specs?.hasStoredTextHeadroom = false
        }
        // A context menu's cutout does not pass to the paragraph that takes the layer
        if ink.mask != nil { ink.mask = nil }
        if let coverageLayer {
            if let presenter, presenter.applying {
                coverageLayer.needsDeferredClear = true
                presenter.pool.notePendingClear(coverageLayer)
            } else {
                coverageLayer.clear()
            }
        } else {
            ink.contents = nil
        }
        textRaster = nil; textRasterKey = nil; textRasterReady = false; textRasterFailed = false; textRasterSpec = nil
        textMore.rasterCovered = .null; textMore.rasterRoom = .null; textMore.rasterBand = false
        textMore.rasterInk = (.null, .null); textMore.paintedSize = .zero; textMore.paintedNamespace = nil
        textMore.rasterFrame = .zero; textMore.rasterScale = 1
        if boxNeedsMount { mountTextBox() }
        if needsTransaction { CATransaction.commit() }
        if boxFilter != nil || presenter?.boxFilters != nil { presenter?.boxFilters?.changed(self) }
    }

    /// Single-colour pixels mount as a bare `CoverageLayer` directly on this view's
    /// layer with no child `UIView` (LLP 1171 D7, expo/exact#3312). Multi-colour
    /// pixels, a numeral roll, UIKit resize and vibrancy need a text box.
    func hostText(_ ink: CALayer) {
        // A box made here, a vibrancy view's too, takes its place at once.
        let made = textBoxLayer == nil
        if made, ink is CoverageLayer, (style["content_transition"]?.string ?? "none") == "none" {
            textRasterLayer = ink
            let host: UIView = clipBox ?? self
            if ink.superlayer !== host.layer {
                if host === self { insertBoxSublayer(ink) }
                else { host.layer.insertSublayer(ink, at: 0) }
                // A vibrancy view takes the pixels in a box (`promoteTextToBox`), placed below
                syncVibrancy()
            }
            if textBoxLayer == nil {
                placeTextRaster()
                return
            }
        }
        if made { CATransaction.begin(); CATransaction.setDisableActions(true) }
        defer { if made { CATransaction.commit() } }
        let box = textBoxLayer ?? makeTextBox()
        if let paint = box.paintLayer, ink.superlayer !== paint { paint.addSublayer(ink) }
        textRasterLayer = ink
        if box.superlayer == nil, syncVibrancy() == nil { mountTextBox() }
        placeTextRaster()
    }

    /// The paragraph's content box follows UIKit's position and size animations (`BoxPartLayer`).
    private func makeTextBox() -> TextBoxLayer {
        let view = TextBoxView(), box = view.box
        textMore.rasterView = view
        textBoxLayer = box
        return box
    }

    /// The text's box or bare ink layer above the box's border (`applyBoxLayer`), under everything else.
    func mountTextBox() {
        let host: UIView = clipBox ?? self
        if let view = specs?.rasterView {
            if view.superview !== host { host.insertSubview(view, at: 0) }
            if host === self { insertBoxSublayer(view.layer) }
        } else if let ink = textRasterLayer, textBoxLayer == nil {
            if host === self { insertBoxSublayer(ink) }
            else if ink.superlayer !== host.layer { host.layer.insertSublayer(ink, at: 0) }
        }
    }

    /// Pixels in this view into a text box made now (`makeTextBox`), at the
    /// place and size they were last placed for. UIKit can animate the box's
    /// position and size, and a vibrancy view can hold it.
    func promoteTextToBox() {
        guard textBoxLayer == nil, let specs, let ink = textRasterLayer, ink is CoverageLayer, ink.superlayer === (clipBox ?? self).layer else { return }
        UIView.performWithoutAnimation {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            let box = makeTextBox(), cast = ink.textCast
            box.position = specs.placedAt
            box.bounds = CGRect(origin: .zero, size: specs.placedSize)
            box.placeLines(around: specs.rasterReach, paintedFor: specs.paintedSize)
            box.paintLayer?.addSublayer(ink)
            ink.frame = specs.inkFrame
            if let cast {
                ink.superlayer?.insertSublayer(cast, below: ink)
                cast.frame = ink.frame
            }
            mountTextBox()
            CATransaction.commit()
        }
    }

    /// The view the paragraph's pixels show in when boxed (`TextBoxView`), else nil for a bare `CoverageLayer`.
    var textView: UIView? { specs?.rasterView }

    /// The top-level layer showing the paragraph's pixels in this view or its clip box:
    /// its text box layer when boxed, else its bare raster layer.
    var textLayer: CALayer? { textBoxLayer ?? textRasterLayer }

    func removeTextBox() {
        if let view = specs?.rasterView { view.removeFromSuperview() } else { textBoxLayer?.removeFromSuperlayer() }
        specs?.rasterView = nil
        textBoxLayer = nil
    }

    /// Where the paragraph's box is drawn in this view: its content box
    /// placed on the device's pixel grid as a box of its own is
    /// (`PixelGrid.place`, from this view's absolute origin), where a label's
    /// frame lies, so its glyphs are as crisp as the box's own edges.
    func textPlace(scale: CGFloat) -> CGPoint {
        let origin = grid?.origin ?? .zero
        let o = laidOutOrigin
        let placed = PixelGrid.place(paragraphBox().offsetBy(dx: -o.x, dy: -o.y), in: origin, scale: origin.scale > 0 ? CGFloat(origin.scale) : scale).drawn.origin
        return CGPoint(x: placed.x + o.x, y: placed.y + o.y)
    }

    /// The paragraph's pixels at its box (`textPlace`), as a label is at
    /// its frame: the text's box layer with the ink inside it where its
    /// pixels lie in the box, or, with no box, the ink there itself. Moved
    /// inside an animation UIKit has open, the box moves with it
    /// (`BoxPartLayer`); what it holds changes only with the pixels
    /// (`showTextRaster`).
    func placeTextRaster() {
        guard let specs, textBoxLayer != nil || textRasterLayer != nil else { return }
        let at = textPlace(scale: textRasterScale), size = paragraphBox().size
        if textBoxLayer == nil, let ink = textRasterLayer {
            // Pixels with no box take their place at once. Ones placed before,
            // in a view the last frame showed, that move or resize in an
            // animation UIKit has open take a box first, which moves with it
            // as a shown view does (`moveOrPlace`).
            let frame = specs.inkFrame.offsetBy(dx: at.x, dy: at.y)
            if ink.frame != .zero, at != specs.placedAt || size != specs.placedSize,
               UIView.areAnimationsEnabled, Presenter.animationMayBeOpen, presenter?.showed(self) == true {
                promoteTextToBox()
            } else if ink.frame != frame {
                if Presenter.animationMayBeOpen {
                    Presenter.withoutAnimation {
                        ink.frame = frame
                        ink.textCast?.frame = frame
                    }
                } else {
                    ink.frame = frame
                    ink.textCast?.frame = frame
                }
            }
            if textBoxLayer == nil { specs.placedAt = at; specs.placedSize = size }
        }
        if let box = textBoxLayer {
            if box.position != at { box.position = at }
            if box.bounds.size != size { box.bounds = CGRect(origin: .zero, size: size) }
            box.placeLines(around: specs.rasterReach, paintedFor: specs.paintedSize)
        }
        // What the pixels answer for in this view: the room they were painted
        // for (the view's bounds then, `TextRasterKey.room`) and the ink past
        // it; a band, only its rows. Bounds that grew since are not theirs
        // until they are painted again or shown to serve them.
        let covered = specs.rasterCovered.offsetBy(dx: at.x, dy: at.y), room = specs.rasterRoom.offsetBy(dx: at.x, dy: at.y)
        let rows = specs.rasterBand ? CGRect(x: room.minX, y: covered.minY, width: room.width, height: covered.height) : room
        textRasterFrame = covered.isNull ? .zero : covered.union(rows)
    }
}

/// A paragraph's worker-rendered pixels (`showTextRaster`): its changes show
/// at once, as under `setDisableActions`, in whatever transaction is open.
class InkLayer: CALayer {
    var hasTextCast = false
    override func action(forKey event: String) -> (any CAAction)? { nil }
}

/// One refresh's clip geometry: each ancestor's accumulated clips (at no
/// reach, at the next frames' travel, and at the lead's) and its offset in
/// the viewport's space, found once per ancestor rather than once per
/// paragraph beneath it. Valid only while no frame or offset changes.
final class TextClips {
    private struct Entry {
        /// Local-to-viewport translation; nil under a transform (convert).
        var shift: CGPoint?
        /// Clips at or above this view per reach (0, soon, reach), in viewport space; `.null` if hidden.
        var c0: CGRect
        var c1: CGRect
        var c2: CGRect
    }
    private var memo: [ObjectIdentifier: Entry] = [:]
    unowned let viewport: UIView
    /// No reach, the travel the next frames will show, and the lead's.
    let soon: CGFloat
    let reach: CGFloat
    package init(_ viewport: UIView, soon: CGFloat, reach: CGFloat) {
        self.viewport = viewport; self.soon = soon; self.reach = reach
        memo.reserveCapacity(64)
    }

    private func entry(_ view: UIView?) -> Entry {
        guard let view else { return Entry(shift: nil, c0: .infinite, c1: .infinite, c2: .infinite) }
        if let known = memo[ObjectIdentifier(view)] { return known }
        var result = entry(view.superview)
        // The document's mount stands in the viewport's place (`DocumentMountIOS.swift`).
        result.shift = view === viewport || view is DocumentMount ? .zero : shift(view, above: result.shift)
        if view.isHidden || view.alpha == 0 {
            result.c0 = .null; result.c1 = .null; result.c2 = .null
        } else if !(result.c0.isNull && result.c1.isNull && result.c2.isNull) && view.clipsTextRaster {
            let box = rect(view.bounds, of: view, shift: result.shift)
            result.c0 = result.c0.intersection(box)
            result.c1 = result.c1.intersection(box.insetBy(dx: -soon, dy: -soon))
            result.c2 = result.c2.intersection(box.insetBy(dx: -reach, dy: -reach))
        }
        memo[ObjectIdentifier(view)] = result
        return result
    }
    private func rect(_ r: CGRect, of view: UIView, shift: CGPoint?) -> CGRect {
        shift.map { r.offsetBy(dx: $0.x, dy: $0.y) } ?? view.convert(r, to: viewport)
    }
    private func shift(_ view: UIView, above: CGPoint?) -> CGPoint? {
        guard let s = above, CATransform3DIsIdentity(view.layer.transform) else { return nil }
        let f = view.frame, b = view.bounds
        return CGPoint(x: s.x + f.minX - b.minX, y: s.y + f.minY - b.minY)
    }
    /// `node`'s bounds in viewport space.
    package func frame(_ node: NodeView) -> CGRect {
        rect(node.bounds, of: node, shift: shift(node, above: entry(node.superview).shift))
    }
    /// Single-pass lookup of viewport frame, visible band (`reach == 0`), and `reach` band when untransformed.
    func classify(_ node: NodeView, reach: CGFloat) -> (frame: CGRect, visible: CGRect, inReach: CGRect)? {
        let index: Int
        if reach == 0 { index = 0 }
        else if reach == soon { index = 1 }
        else if reach == self.reach { index = 2 }
        else { return nil }
        guard node.window != nil else { return (.zero, .zero, .zero) }
        let above = entry(node.superview)
        guard let own = shift(node, above: above.shift) else { return nil }
        let bounds = node.bounds
        let frame = bounds.offsetBy(dx: own.x, dy: own.y)
        if node.isHidden || node.alpha == 0 { return (frame, .zero, .zero) }
        func clipRect(_ clip: CGRect) -> CGRect {
            guard !clip.isNull else { return .zero }
            if clip.isInfinite { return bounds }
            let band = frame.intersection(clip)
            guard !band.isNull else { return .zero }
            return band.offsetBy(dx: -own.x, dy: -own.y).intersection(bounds)
        }
        let visible = clipRect(above.c0)
        let inReach = index == 0 ? visible : clipRect(index == 1 ? above.c1 : above.c2)
        return (frame, visible, inReach)
    }
    /// What `Presenter.textBand` finds by walking, for this reach or none;
    /// nil for any other reach, and outside the viewport or under a
    /// transform, where clips meet as their bounding boxes in the
    /// viewport's space (a rotated parent's covers a corner its own bounds
    /// do not) and only the walk is exact.
    func band(_ node: NodeView, reach: CGFloat) -> CGRect? {
        let index: Int
        if reach == 0 { index = 0 }
        else if reach == soon { index = 1 }
        else if reach == self.reach { index = 2 }
        else { return nil }
        if node.isHidden || node.alpha == 0 { return .zero }
        let above = entry(node.superview)
        guard let own = shift(node, above: above.shift) else { return nil }
        let clip = index == 0 ? above.c0 : (index == 1 ? above.c1 : above.c2)
        guard !clip.isNull else { return .zero }
        if clip.isInfinite { return node.bounds }
        let band = rect(node.bounds, of: node, shift: own).intersection(clip)
        guard !band.isNull else { return .zero }
        return band.offsetBy(dx: -own.x, dy: -own.y).intersection(node.bounds)
    }
}

extension Presenter {
    func noteOwedText(_ node: NodeView) {
        // Invalidation precedes the op's new style. Numerals eligibility reads
        // text caches, so wait until the batch has installed the new values.
        if applying && changedText.contains(node.id) { return }
        if node.isParagraph && textViews[node.id] === node && !node.textRasterSettled && node.usesTextRaster {
            owedText.insert(node.id)
        } else { owedText.remove(node.id) }
    }

    /// Every clipping ancestor participates; an inner scroller can itself sit
    /// outside an outer viewport. All geometry stays in the paragraph's space.
    private func textBand(_ node: NodeView, reach: CGFloat) -> CGRect {
        guard node.window != nil else { return .zero }
        if let band = textClips?.band(node, reach: reach) { return band }
        var result = node.bounds
        var ancestor: UIView? = node
        while let view = ancestor {
            if view.isHidden || view.alpha == 0 { return .zero }
            if view !== node && view.clipsTextRaster {
                result = result.intersection(node.convert(view.bounds, from: view).insetBy(dx: -reach, dy: -reach))
            }
            #if os(iOS)
            // UIKit portals a context menu preview from a hidden, offscreen container
            // (UITransitionView), so the preview view itself is its visibility and clip root.
            if view is ContextMenuHost.PreviewView { break }
            #endif
            ancestor = view.superview
        }
        return result.isNull ? .zero : result
    }
    func textScrollportRect(_ node: NodeView) -> CGRect { textBand(node, reach: 0) }
    /// What a refresh paints now rather than on a worker: what shows, and
    /// during a refresh what the next frames' travel will show.
    func textUrgentRect(_ node: NodeView) -> CGRect { textBand(node, reach: textClips?.soon ?? 0) }
    func textIsVisible(_ node: NodeView) -> Bool { !textScrollportRect(node).isEmpty }
    /// A canvas that shows without pixels gets its first ones before the frame commits, as a paragraph does.
    func landShownCanvases() { canvas2d.landFirstPixels { views[$0].map(textIsVisible) == true } }
    func textPreparationRect(_ node: NodeView) -> CGRect {
        let visible = textScrollportRect(node)
        guard visible.isEmpty else { return visible }
        let reach = max(viewport.bounds.height, textClips?.reach ?? 0)
        let prepared = textBand(node, reach: reach)
        let limit = viewport.bounds.height
        guard !prepared.isEmpty, limit > 0, prepared.height > limit else { return prepared }
        // Fast travel discovers paragraphs more than a viewport ahead; clamp to one
        // viewport at the edge the reader reaches first so the band stays bounded.
        let frame = textClips?.frame(node) ?? node.convert(node.bounds, to: viewport)
        let y = frame.maxY <= viewport.bounds.minY ? prepared.maxY - limit : prepared.minY
        return CGRect(x: prepared.minX, y: y, width: prepared.width, height: limit)
    }

    /// Before the frame commits (the scroll callback, a rescue): a paragraph
    /// that shows without pixels for what shows gets them now, from its
    /// worker if that has finished or is running, else painted here — the
    /// reader never sees it blank (LLP 1050.000 D1). When every attached
    /// paragraph that uses a raster has it whole, no geometry is read. True while
    /// a paragraph within reach lacks pixels: the pump's refresh has work then.
    @discardableResult
    package func paintVisibleText() -> Bool {
        guard !applying else { return true }
        landShownCanvases()
        // UIKit may paint a transition after changing the window but before
        // delivering the descendants’ didMoveToWindow callbacks.
        for id in movingText {
            if let node = textViews[id] { noteOwedText(node) }
        }
        reconcileTextNamespace()
        #if DEBUG
        let expected = Set(textViews.values.filter { !$0.textRasterSettled && $0.usesTextRaster }.map(\.id))
        assert(owedText == expected, "text owed: missing \(expected.subtracting(owedText).sorted()), extra \(owedText.subtracting(expected).sorted())")
        #endif
        guard !owedText.isEmpty else { return false }
        #if DEBUG
        textSurfaceBuilds += 1
        #endif
        let port = viewport.bounds
        let culls = viewport.clipsToBounds
        let presentedViews = presentations(includingRetiring: true)
        func presented(_ node: UIView) -> Bool { !presentedViews.isEmpty && presentedViews.contains { node.isDescendant(of: $0) } }
        var clips: TextClips?
        defer { textClips = nil }
        var owed = false
        // A paragraph that never rasters (it truncates as it paints, say)
        // is out before its geometry, which is most of a scan's cost.
        func unsettled(_ node: NodeView) -> Bool { !node.bounds.isEmpty && node.canRasterText }
        var missing: [NodeView] = []
        textIndex.visitOwed(owedText, in: textViews, reach: 0, viewport: viewport) { node in
            guard unsettled(node) else { return true }
            let c = clips ?? TextClips(viewport, soon: 0, reach: port.height)
            clips = c; textClips = c
            let visible: CGRect
            if let info = c.classify(node, reach: 0) {
                if culls && !presented(node) && !info.frame.intersects(port) { return true }
                visible = info.visible
            } else {
                if culls && !presented(node) && !c.frame(node).intersects(port) { return true }
                visible = textScrollportRect(node)
            }
            guard !visible.isEmpty else { return true }
            owed = true
            guard !node.textRasterCovers(visible) else { return true }
            missing.append(node)
            return true
        }
        if !missing.isEmpty {
            missing.sort { $0.id < $1.id }
            textRasters.ensureUrgent(missing)
        }
        // The refresh has work while a paragraph within its least lead
        // (a viewport) lacks pixels. A nested scroller's own port can be
        // near its paragraphs while an outer scroller clips them all away.
        if !owed {
            textIndex.visitOwed(owedText, in: textViews, reach: port.height, viewport: viewport) { node in
                guard unsettled(node) else { return true }
                if clips == nil { clips = TextClips(viewport, soon: 0, reach: port.height); textClips = clips }
                owed = !textBand(node, reach: port.height).isEmpty
                return !owed
            }
        }
        return owed
    }

    /// Paint motion's colour reaches the screen with its value (LLP 1062
    /// D6): a paragraph whose presented colour a batch changed is painted
    /// as the batch ends, where it shows, not on a worker a frame later.
    /// The paragraphs a batch invalidated (`changedText`) show their current text in
    /// the batch's frame, where they show (LLP 1116.005 D4), as UIKit draws a
    /// label's new text in the commit that sets it, never the old words a
    /// frame longer while a worker paints.
    func paintChangedText() {
        guard !changedText.isEmpty else { return }
        let ids = changedText
        changedText = []
        // Each clipping ancestor's geometry once, not once per paragraph
        // (a log's hundred rows, each given its neighbour's words).
        textClips = TextClips(viewport, soon: 0, reach: 0)
        defer { textClips = nil }
        let run = {
            self.textRasters.ensureUrgent(ids.compactMap { id in
                guard let node = self.views[id], node.canRasterText, !node.bounds.isEmpty, self.textIsVisible(node) else { return nil }
                return node
            })
        }
        if !Presenter.animationMayBeOpen { Presenter.withoutAnimation(run) } else { run() }
    }

    func paintPresentedText() {
        guard !presentedText.isEmpty else { return }
        let ids = presentedText
        presentedText = []
        textRasters.ensureUrgent(ids.compactMap { id in
            guard let node = views[id], node.canRasterText, !node.bounds.isEmpty, textIsVisible(node) else { return nil }
            return node
        }, now: true)
    }

    /// Called after layout/scroll returns. What shows without pixels is
    /// painted (as `paintVisibleText`); built paragraphs within the lead get
    /// worker jobs, nearest first, what the next frames of travel
    /// (`velocity`, points a second, over `interval`) will show before the
    /// rest. At speed, what the list has carried past gets none, and its
    /// unstarted jobs are dropped. Each ancestor's clip is found once
    /// (`TextClips`), each paragraph's distance from the viewport once.
    /// True while jobs wait for room or time.
    @discardableResult
    func refreshVisibleText(deadline: TimeInterval? = nil, velocity: CGFloat = 0, interval: TimeInterval = 1.0 / 60) -> Bool {
        guard !applying else { return true }
        reconcileTextNamespace()
        guard !owedText.isEmpty else { return false }
        let port = viewport.bounds
        let soon = min(port.height, abs(velocity) * CGFloat(interval) * 2)
        // A quarter second of travel, at least a viewport.
        let reach = max(port.height, abs(velocity) / 4)
        let clips = TextClips(viewport, soon: 0, reach: reach)
        textClips = clips
        defer { textClips = nil }
        // More than two viewports a second: what is behind will not show.
        let fast = abs(velocity) > port.height * 2
        func passed(_ r: CGRect) -> Bool { fast && (velocity > 0 ? r.maxY <= port.minY : r.minY >= port.maxY) }

        // The viewport clips its content: a paragraph farther than the reach
        // from it has no band, so its distance alone rules it out.
        let culls = viewport.clipsToBounds
        let presentations = surfaces(includingRetiring: true).filter { $0.kind != .document }
        let hasPresentations = !presentations.isEmpty
        func presented(_ node: UIView) -> Bool { hasPresentations && presentations.contains { node.isDescendant(of: $0.view) } }
        if textRasters.inFlight > 0 { textRasters.abandonStale { !presented($0) && passed(clips.frame($0)) } }
        var ranked: [(distance: CGFloat, node: NodeView, visible: CGRect?)] = []
        ranked.reserveCapacity(owedText.count)
        textIndex.visitOwed(owedText, in: textViews, reach: reach, viewport: viewport) { node in
            guard !node.bounds.isEmpty, node.canRasterText else { return true }
            let isPresented = presented(node)
            if let info = clips.classify(node, reach: reach) {
                let distance = isPresented ? 0 : max(0, port.minY - info.frame.maxY, info.frame.minY - port.maxY)
                guard !(culls && distance > reach), (isPresented || !passed(info.frame)), !info.inReach.isEmpty else { return true }
                ranked.append((distance, node, info.visible))
                return true
            }
            let r = clips.frame(node)
            let distance = isPresented ? 0 : max(0, port.minY - r.maxY, r.minY - port.maxY)
            guard !(culls && distance > reach), (isPresented || !passed(r)), !textBand(node, reach: reach).isEmpty else { return true }
            ranked.append((distance, node, nil))
            return true
        }
        ranked.sort { $0.distance == $1.distance ? $0.node.id < $1.node.id : $0.distance < $1.distance }
        let displayScale = max(1, viewport.window?.screen.scale ?? viewport.traitCollection.displayScale)
        var deferred = false
        for (distance, node, cachedVisible) in ranked {
            let visible = cachedVisible ?? textScrollportRect(node)
            if !visible.isEmpty && !node.textRasterCovers(visible) {
                textRasters.ensure(node, urgent: true, scale: displayScale)
                continue
            }
            guard !node.textRasterSettled else { continue }
            if !textRasters.hasRoom || deadline.map({ CACurrentMediaTime() >= $0 }) == true {
                deferred = true
                if distance > 0 { break }
                continue
            }
            let priority: Operation.QueuePriority = distance == 0 ? .veryHigh : distance <= soon ? .high : .normal
            if !textRasters.ensure(node, urgent: false, priority: priority, scale: displayScale) { deferred = true }
        }
        return deferred
    }
    func settlePump() {
        leaves?.settle()
        scrollPump.settle()
        textRasters.settleVisible(textViews.values.filter { textIsVisible($0) })
    }
}
#endif
