// @ref LLP 1072 — pre-raster eligible paragraphs in an off-main virtualized
// list fill batch while it waits to land, so main-thread mount and Core
// Animation display find finished coverage/pixel rasters already prepared.
#if os(iOS) || os(tvOS)
import UIKit
import CoreText
import ExactCore

/// Main-thread trait and text-engine snapshot captured when a list posts an
/// asynchronous fill (`ExactSession.sendFill`), so the owner thread resolves
/// the exact `TextRasterKey` that `NodeView.paragraphSpec()` and
/// `TextRasterizer.ensure(_:urgent:)` will later compute on main.
struct FillTextEnvironment {
    let scale: CGFloat
    let dark: Bool
    let effectiveContrast: Bool
    let elevated: Bool
    let painterNamespace: Int
    let themeGeneration: Int
    let systemGeneration: Int
    let language: String
    let defaultInk: [Double]
    let token: UInt64
    weak var rasterizer: TextRasterizer?
    weak var measurer: TextEngine?
    weak var runtime: Runtime?
}

/// Carries `FillTextEnvironment` onto `exact.owner` when a fill batch completes
/// and dispatches bounded off-main raster jobs onto `RegionTextExecutor.queue`.
struct FillTextPreraster {
    private let env: FillTextEnvironment

    init(_ env: FillTextEnvironment) {
        self.env = env
    }

    /// Runs on `exact.owner` with the decoded fill batch before it lands on main.
    @discardableResult
    func start(_ completion: RuntimeCompletion) -> Int {
        guard let rasterizer = env.rasterizer,
              let measurer = env.measurer,
              let runtime = env.runtime,
              !completion.batch.held,
              runtime.accepts(completion.lease),
              rasterizer.preraster.isTokenCurrent(env.token) else { return 0 }
        return Self.enqueue(batch: completion.batch, env: env, rasterizer: rasterizer, measurer: measurer)
    }

    private struct Candidate {
        let id: UInt32
        var style: NodeStyle
        var props: [String: String]
        var frame: CGRect?
        var contentBox: CGRect?
        var inlineRuns: [InlineText]?
        var excluded = false
    }

    /// Scans `batch.ops` on `exact.owner`, builds `TextRasterJob`s for eligible
    /// newly created paragraphs, and schedules them on `RegionTextExecutor.queue`.
    @discardableResult
    static func enqueue(batch: Batch, env: FillTextEnvironment, rasterizer: TextRasterizer, measurer: TextEngine) -> Int {
        guard !batch.ops.isEmpty, rasterizer.preraster.isTokenCurrent(env.token) else { return 0 }

        var candidateOrder: [UInt32] = []
        var candidates: [UInt32: Candidate] = [:]
        var createdKinds: [UInt32: String] = [:]
        var parentOf: [UInt32: UInt32] = [:]
        var blockingBoxes: Set<UInt32> = []

        for op in batch.ops {
            switch op.op {
            case .language, .roles:
                // Document-wide language or theme changes can invalidate the snapshot.
                return 0
            case .create:
                createdKinds[op.id] = op.kind
                if op.kind == "text" {
                    candidateOrder.append(op.id)
                    candidates[op.id] = Candidate(id: op.id, style: op.style, props: op.props)
                }
                if blocksSubtree(kind: op.kind, style: op.style) {
                    blockingBoxes.insert(op.id)
                }
            case .style:
                if candidates[op.id] != nil {
                    candidates[op.id]?.style = op.style
                }
                if let kind = createdKinds[op.id] {
                    if blocksSubtree(kind: kind, style: op.style) {
                        blockingBoxes.insert(op.id)
                    } else {
                        blockingBoxes.remove(op.id)
                    }
                }
            case .props:
                guard candidates[op.id] != nil else { continue }
                for key in op.clear { candidates[op.id]?.props.removeValue(forKey: key) }
                for (key, value) in op.props { candidates[op.id]?.props[key] = value }
            case .frame:
                if candidates[op.id] != nil {
                    candidates[op.id]?.frame = CGRect(x: op.x, y: op.y, width: op.w, height: op.h)
                }
            case .fieldContent:
                if candidates[op.id] != nil {
                    candidates[op.id]?.contentBox = op.contentRect
                }
            case .paragraph:
                if candidates[op.id] != nil {
                    candidates[op.id]?.inlineRuns = op.runs
                }
            case .flow, .fragments, .destroy:
                if candidates[op.id] != nil {
                    candidates[op.id]?.excluded = true
                }
            case .children:
                for child in op.ids { parentOf[child] = op.id }
            case .layoutPromote:
                if let children = op.layoutChildren {
                    for child in children { parentOf[child.id] = op.id }
                }
            default:
                break
            }
        }

        guard !candidateOrder.isEmpty else { return 0 }

        let store = rasterizer.preraster
        let maxBatch = FillPrerasterStore.maxBatchEntries
        var seenInBatch = Set<TextRasterKey>()
        seenInBatch.reserveCapacity(min(candidateOrder.count, maxBatch))
        var submitted = 0

        for id in candidateOrder {
            if submitted >= maxBatch { break }
            guard store.isTokenCurrent(env.token), let candidate = candidates[id] else { break }
            guard !hasBlockingAncestor(id, parentOf: parentOf, blockingBoxes: blockingBoxes) else { continue }
            guard let key = rasterKey(for: candidate, env: env) else { continue }
            let anyRoom = key.anyRoom
            guard seenInBatch.insert(anyRoom).inserted else { continue }
            let lookup = FillPrerasterStore.LookupKey(
                anyRoom: anyRoom,
                namespace: env.painterNamespace,
                theme: env.themeGeneration,
                system: env.systemGeneration
            )
            guard !store.contains(lookup, token: env.token) else { continue }
            guard let job = buildJob(key: key, measurer: measurer) else { continue }
            if store.submit(lookup: lookup, key: key, token: env.token, diagnosticNode: id, job: job, rasterizer: rasterizer) {
                submitted += 1
            } else if !store.isTokenCurrent(env.token) {
                break
            }
        }
        return submitted
    }

    private static func hasTextDecorationLine(_ style: NodeStyle) -> Bool {
        guard let lines = style["text_decoration_line"]?.string else { return false }
        return !lines.isEmpty && lines != "none"
    }

    private static func blocksSubtree(kind: String, style: NodeStyle) -> Bool {
        kind == "canvas"
            || style["color_scheme"] != nil
            || hasTextDecorationLine(style)
            || style["display"]?.string == "none"
    }

    private static func hasBlockingAncestor(_ id: UInt32, parentOf: [UInt32: UInt32], blockingBoxes: Set<UInt32>) -> Bool {
        guard !blockingBoxes.isEmpty else { return false }
        var current = parentOf[id]
        var steps = 0
        while let parent = current, steps < 64 {
            if blockingBoxes.contains(parent) { return true }
            current = parentOf[parent]
            steps += 1
        }
        return false
    }

    /// Computes the exact `TextRasterKey` that `NodeView.paragraphSpec()` and
    /// `TextRasterizer.key(_:scale:urgent:)` will produce when this candidate
    /// mounts, or `nil` if the paragraph depends on main-thread view state or
    /// exceeds single-bitmap raster bounds.
    private static func rasterKey(for candidate: Candidate, env: FillTextEnvironment) -> TextRasterKey? {
        guard !candidate.excluded,
              let frame = candidate.frame,
              frame.width > 0, frame.height > 0, frame.width.isFinite, frame.height.isFinite,
              candidate.style["display"]?.string != "none",
              candidate.style["background_clip"]?.string != "text",
              (candidate.style["content_transition"]?.string ?? "none") == "none",
              candidate.style["color_scheme"] == nil,
              !cssVisibilityHides(candidate.style),
              candidate.props["markup"] != "markdown",
              !candidate.style.values.contains(where: \.namesTint) else { return nil }

        let layout = CGRect(origin: .zero, size: frame.size)
        var box = candidate.contentBox ?? layout
        let down = candidate.props["textOffset"].flatMap(Double.init).map { CGFloat($0) } ?? 0
        box.origin.y += down
        box.size.height = max(0, box.height - down)
        let itemWidth = candidate.props["textWidth"].flatMap(Double.init).map { CGFloat($0) }
        box.origin.x += candidate.props["textLeft"].flatMap(Double.init).map { CGFloat($0) } ?? 0
        if let itemWidth { box.size.width = itemWidth }
        let room = layout.offsetBy(dx: -box.minX, dy: -box.minY)
        guard room.height <= 4096,
              room.width * room.height * env.scale * env.scale * 4 <= TextRasterizer.maximumBytes else { return nil }

        guard let spec = paragraphSpec(for: candidate, env: env) else { return nil }
        return TextRasterKey(spec: spec, size: box.size, box: CGRect(origin: .zero, size: box.size), scale: env.scale, room: room)
    }

    /// Mirrors `NodeView.paragraphSpec()` for plain-text and non-image inline
    /// paragraphs without touching `UIView` or main-thread tint state.
    private static func paragraphSpec(for candidate: Candidate, env: FillTextEnvironment) -> Spec? {
        let style = candidate.style, props = candidate.props
        let ink = style["text_color"]?.textChannels(dark: env.dark, contrast: env.effectiveContrast, elevated: env.elevated) ?? env.defaultInk
        var runs: [Run]
        var strut: Run

        if let value = props["text"] {
            let run = InlineText.run(value, style: style, href: props["href"] ?? "",
                                     dark: env.dark, contrast: env.effectiveContrast, elevated: env.elevated,
                                     tint: nil, boxId: candidate.id)
            runs = [run]
            strut = run
            strut.text = ""
        } else if let inlineText = candidate.inlineRuns, !inlineText.isEmpty {
            guard !inlineText.contains(where: { $0.namesTint || $0.lightRun.box != nil }) else { return nil }
            let painted = inlineText.filter(\.paints)
            runs = painted.map { $0.run(dark: env.dark, contrast: env.effectiveContrast, elevated: env.elevated, tint: nil) }
            let decorates = inlineText.contains { !$0.paints && !$0.lightRun.decoration.isEmpty }
            let backs = inlineText.contains {
                guard !$0.paints else { return false }
                let run = $0.run(dark: env.dark, contrast: env.effectiveContrast, elevated: env.elevated, tint: nil)
                return run.background != nil || run.border != nil
            }
            let byId = Dictionary(inlineText.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
            for (i, leaf) in painted.enumerated() {
                runs[i].opacity = leaf.opacityGroups(in: byId)
                runs[i].backgroundOpacity = runs[i].opacity
            }
            if decorates {
                for (i, leaf) in painted.enumerated() {
                    var up = byId[leaf.parent]
                    while let run = up {
                        up = byId[run.parent]
                        guard !run.lightRun.decoration.isEmpty else { continue }
                        let paint = run.run(dark: env.dark, contrast: env.effectiveContrast, elevated: env.elevated, tint: nil)
                        var stroke = paint.decorationSpec.own
                        if stroke.color == nil { stroke.color = paint.color ?? ink }
                        stroke.fontSize = paint.size
                        stroke.boxId = run.id
                        runs[i].propagate(paint.decoration, stroke: stroke)
                    }
                }
            }
            if backs {
                for (i, leaf) in painted.enumerated() {
                    var up = byId[leaf.parent]
                    while let run = up {
                        up = byId[run.parent]
                        let paint = run.run(dark: env.dark, contrast: env.effectiveContrast, elevated: env.elevated, tint: nil)
                        guard !paint.hidden, paint.background != nil || paint.border != nil else { continue }
                        if runs[i].background == nil && runs[i].border == nil {
                            (runs[i].background, runs[i].border) = (paint.background, paint.border)
                            (runs[i].backgroundBox, runs[i].backgroundRadii) = (paint.backgroundBox, paint.backgroundRadii)
                            (runs[i].backgroundBefore, runs[i].backgroundAfter) = (paint.backgroundBefore, paint.backgroundAfter)
                            (runs[i].backgroundAbove, runs[i].backgroundBelow) = (paint.backgroundAbove, paint.backgroundBelow)
                            runs[i].boxDecorationBreakClone = paint.boxDecorationBreakClone
                            runs[i].backgroundOpacity = run.opacityGroups(in: byId)
                        } else if paint.backgroundBox != 0 {
                            runs[i].outerBackgrounds.append(OuterBackground(
                                color: paint.background ?? [0, 0, 0, 0], box: paint.backgroundBox,
                                radii: paint.backgroundRadii,
                                before: paint.backgroundBefore, after: paint.backgroundAfter,
                                above: paint.backgroundAbove, below: paint.backgroundBelow,
                                border: paint.border, opacity: run.opacityGroups(in: byId),
                                clone: paint.boxDecorationBreakClone
                            ))
                        }
                    }
                }
            }
            if !runs.contains(where: {
                $0.border != nil || $0.boxDecorationBreakClone || !$0.outerBackgrounds.isEmpty
                    || ($0.background != nil && ($0.backgroundRadii.contains { !$0.isZero }
                        || $0.backgroundBefore != 0 || $0.backgroundAfter != 0
                        || $0.backgroundAbove != 0 || $0.backgroundBelow != 0))
            }) && !runs.contains(where: { $0.inlineStart != 0 || $0.inlineEnd != 0 || !$0.cloneEdges.isEmpty }) {
                for i in runs.indices {
                    runs[i].backgroundBox = 0
                    runs[i].backgroundRadii = []
                    runs[i].outerBackgrounds = []
                }
            }
            if let lines = style["text_decoration_line"]?.string, !lines.isEmpty, lines != "none" {
                let paint = RunPaintRows(style)
                var stroke = paint.resolveDecoration(dark: env.dark, contrast: env.effectiveContrast, elevated: env.elevated,
                                                     tint: nil, fontSize: CGFloat(style["font_size"]?.number ?? 16), boxId: candidate.id).own
                if stroke.color == nil { stroke.color = ink }
                for i in runs.indices { runs[i].propagate(lines, stroke: stroke) }
            }
            strut = InlineText.run("", style: style, href: props["href"] ?? "",
                                   dark: env.dark, contrast: env.effectiveContrast, elevated: env.elevated,
                                   tint: nil, boxId: candidate.id)
        } else {
            return nil
        }

        var spec = TextStyle.spec(runs: runs, style: style, props: props, strut: strut,
                                  color: ink, language: env.language, flow: false)
        spec.gatherShadows()
        return spec
    }

    /// Mirrors `TextRasterizer.jobWithLines(_:key:engine:)` using `text.measurer`
    /// on `exact.owner`, reusing the `TextAnswers` glyph layout just produced by
    /// the fill's measurement pass.
    private static func buildJob(key: TextRasterKey, measurer: TextEngine) -> TextRasterJob? {
        let layout = measurer.measuredLayout(key.spec, width: key.box.width)
        let paragraph = layout.lines == nil ? measurer.paragraph(key.spec, width: key.box.width) : nil
        guard let geometry = layout.lines ?? paragraph.map(LineGeometry.init) else { return nil }
        let glyphs = layout.glyphs
        let justifies = key.spec.align == 3
        let shadow = key.spec.hdrShadow.map(TextRunShadow.init)
        let measuredColor = TextEngine.color(key.spec.color).cgColor
        let fastGlyphs = glyphs.map { TextRasterJob.canUseMeasuredGlyphs($0, color: measuredColor) } == true
            && !key.spec.ellipsis && geometry.clamped == nil && !justifies && shadow == nil
        let copiedSource: NSAttributedString
        let insets: LineInsets
        if fastGlyphs {
            copiedSource = TextRasterizer.emptyAttributed
            insets = LineInsets()
        } else {
            let source = paragraph?.shape?.attributed ?? measurer.attributed(key.spec)
            copiedSource = source.copy() as! NSAttributedString
            insets = paragraph?.insets ?? LineInsets(key.spec, source: source)
        }
        let lines = fastGlyphs ? (geometry.ranges, geometry.baselines) : TextRasterizer.lines(geometry, in: key)
        return TextRasterJob(
            source: copiedSource, ranges: lines.0, baselines: lines.1,
            flush: key.spec.align == 1 ? 0.5 : key.spec.align == 2 ? 1 : 0,
            whiteSpace: key.spec.whiteSpace, justifies: justifies, insets: insets,
            box: key.box, size: key.size, scale: key.scale, clip: key.clip, room: key.room,
            ellipsis: key.spec.ellipsis, crop: true, clamped: geometry.clamped, shadow: shadow,
            antialiased: key.spec.antialiased,
            measuredGlyphs: fastGlyphs ? glyphs : nil,
            measuredColor: measuredColor
        )
    }
}

/// Thread-safe bounded store of in-flight and completed pre-rasterized fill
/// paragraphs. Entries retain finished `.coverage(TextCoverage)` masks until a
/// mounting view consumes them on main, then promote to `TextRasterizer.kept`
/// as stripped glyph values (`TextDrawing`) so steady-state memory stays flat.
final class FillPrerasterStore {
    struct LookupKey: Hashable {
        let anyRoom: TextRasterKey
        let namespace: Int
        let theme: Int
        let system: Int
    }

    struct Waiter {
        weak var node: NodeView?
        let key: TextRasterKey
        let namespace: Int
        let incarnation: UInt64
    }

    final class Entry {
        let lookup: LookupKey
        let key: TextRasterKey
        let token: UInt64
        let diagnosticNode: UInt32
        let group = DispatchGroup()
        weak var operation: Operation?
        var used: UInt64
        var bytes = 0
        var urgentWaiters = 0
        var waiters: [Waiter] = []
        var notified = false

        enum State {
            case queued
            case running
            case abandoned
            case finished(TextRasterImage?)
            case consumed
        }
        var state = State.queued

        init(lookup: LookupKey, key: TextRasterKey, token: UInt64, diagnosticNode: UInt32, used: UInt64) {
            self.lookup = lookup
            self.key = key
            self.token = token
            self.diagnosticNode = diagnosticNode
            self.used = used
        }
    }

    static let maxBatchEntries = 128
    static let maxStoredEntries = 256
    static let maxStoredBytes = 8 * 1024 * 1024
    static let maxEntryBytes = 512 * 1024

    private let lock = NSLock()
    private var entries: [LookupKey: Entry] = [:]
    private var storedBytes = 0
    private var clock: UInt64 = 0
    private var token: UInt64 = 1

    #if DEBUG
    struct Stats {
        var submitted = 0
        var completed = 0
        var hits = 0
        var waitHits = 0
        var attachedWaiters = 0
        var abandonedOnUrgent = 0
        var urgentMainRasters = 0
        var urgentCoveragePaints = 0
        var workerRasters = 0
    }
    private var stats = Stats()
    var enabled = true

    func snapshotStats() -> Stats {
        lock.withLock { stats }
    }

    func resetStats() {
        lock.withLock { stats = Stats() }
    }

    func recordUrgentMainRaster() {
        lock.withLock { stats.urgentMainRasters += 1 }
    }

    func recordUrgentCoveragePaint() {
        lock.withLock { stats.urgentCoveragePaints += 1 }
    }

    func recordWorkerRaster() {
        lock.withLock { stats.workerRasters += 1 }
    }

    var storedCount: Int {
        lock.withLock { entries.count }
    }

    var currentStoredBytes: Int {
        lock.withLock { storedBytes }
    }

    /// Waits deterministically for all queued/running pre-raster jobs to finish.
    @discardableResult
    func waitAll(timeout: TimeInterval = 5) -> Bool {
        let deadline = CACurrentMediaTime() + timeout
        while true {
            let pending = lock.withLock {
                entries.values.filter {
                    switch $0.state {
                    case .queued, .running: return true
                    case .abandoned, .finished, .consumed: return false
                    }
                }
            }
            if pending.isEmpty { return true }
            for entry in pending {
                let left = max(0, deadline - CACurrentMediaTime())
                if entry.group.wait(timeout: .now() + left) != .success { return false }
            }
        }
    }
    #endif

    func currentToken() -> UInt64 {
        lock.withLock { token }
    }

    func isTokenCurrent(_ expected: UInt64) -> Bool {
        lock.withLock { token == expected }
    }

    func contains(_ lookup: LookupKey, token expected: UInt64) -> Bool {
        lock.withLock { token == expected && entries[lookup] != nil }
    }

    /// Cancels queued operations and drops all stored pre-raster entries.
    func invalidate() {
        let dropped: [Operation] = lock.withLock {
            token &+= 1
            var ops: [Operation] = []
            ops.reserveCapacity(entries.count)
            for entry in entries.values {
                if case .queued = entry.state {
                    entry.state = .abandoned
                    if let op = entry.operation { ops.append(op) }
                }
                entry.waiters.removeAll()
            }
            entries.removeAll()
            storedBytes = 0
            return ops
        }
        for op in dropped { op.cancel() }
    }

    func submit(lookup: LookupKey, key: TextRasterKey, token expected: UInt64, diagnosticNode: UInt32,
                job: TextRasterJob, rasterizer: TextRasterizer) -> Bool {
        let operation: BlockOperation? = lock.withLock {
            guard token == expected, entries[lookup] == nil else { return nil }
            if entries.count >= Self.maxStoredEntries {
                evictOldestFinished(targetEntries: Self.maxStoredEntries - 1, targetBytes: Self.maxStoredBytes)
                guard entries.count < Self.maxStoredEntries else { return nil }
            }
            clock &+= 1
            let entry = Entry(lookup: lookup, key: key, token: expected, diagnosticNode: diagnosticNode, used: clock)
            entry.group.enter()
            let op = BlockOperation { [weak self, weak rasterizer] in
                guard let self, self.beginWork(entry) else { return }
                let post = Presenter.signpostLog.signpostsEnabled ? Presenter.signposts.beginInterval("text-raster-preraster") : nil
                let image = job.renderPrepared(node: entry.diagnosticNode)
                if let post { Presenter.signposts.endInterval("text-raster-preraster", post) }
                self.finishWork(entry, image: image, rasterizer: rasterizer)
            }
            op.queuePriority = .normal
            op.completionBlock = { entry.group.leave() }
            entry.operation = op
            entries[lookup] = entry
            #if DEBUG
            stats.submitted += 1
            #endif
            return op
        }
        guard let operation else { return false }
        RegionTextExecutor.queue.addOperation(operation)
        return true
    }

    private func beginWork(_ entry: Entry) -> Bool {
        lock.withLock {
            guard token == entry.token, case .queued = entry.state else {
                if case .queued = entry.state { entry.state = .abandoned }
                if entries[entry.lookup] === entry { entries.removeValue(forKey: entry.lookup) }
                return false
            }
            entry.state = .running
            return true
        }
    }

    private static func imageBytes(_ image: TextRasterImage, key: TextRasterKey) -> Int {
        let ink: Int
        switch image.content {
        case .pixels(let pixels): ink = pixels.bytesPerRow * pixels.height
        case .drawn(let drawing): ink = drawing.bytes
        case .coverage(let coverage): ink = coverage.bytes
        }
        let text = key.spec.runs.reduce(0) { $0 + $1.text.utf8.count }
        return ink + (image.cast.map { $0.bytesPerRow * $0.height } ?? 0) + text
    }

    private func finishWork(_ entry: Entry, image: TextRasterImage?, rasterizer: TextRasterizer?) {
        let notify: Bool = lock.withLock {
            guard token == entry.token else {
                entry.state = .abandoned
                if entries[entry.lookup] === entry { entries.removeValue(forKey: entry.lookup) }
                return false
            }
            let bytes = image.map { Self.imageBytes($0, key: entry.key) } ?? 0
            if entry.waiters.isEmpty && entry.urgentWaiters == 0 && (image == nil || bytes > Self.maxEntryBytes) {
                entry.state = .abandoned
                if entries[entry.lookup] === entry { entries.removeValue(forKey: entry.lookup) }
                return false
            }
            entry.state = .finished(image)
            entry.bytes = bytes
            clock &+= 1
            entry.used = clock
            if entries[entry.lookup] === entry {
                storedBytes += bytes
                #if DEBUG
                if image != nil { stats.completed += 1 }
                #endif
                if storedBytes > Self.maxStoredBytes || entries.count > Self.maxStoredEntries {
                    evictOldestFinished(
                        targetEntries: Self.maxStoredEntries * 3 / 4,
                        targetBytes: Self.maxStoredBytes * 3 / 4,
                        keeping: entry
                    )
                }
            }
            if !entry.waiters.isEmpty && !entry.notified {
                entry.notified = true
                return true
            }
            return false
        }
        if notify {
            DispatchQueue.main.async { [weak rasterizer] in
                rasterizer?.publishPreraster(entry)
            }
        }
    }

    /// Evicts oldest finished entries that have no attached waiters. Caller holds `lock`.
    private func evictOldestFinished(targetEntries: Int, targetBytes: Int, keeping keptEntry: Entry? = nil) {
        let candidates = entries.values.filter { entry in
            guard entry !== keptEntry, entry.waiters.isEmpty, entry.urgentWaiters == 0 else { return false }
            if case .finished = entry.state { return true }
            return false
        }.sorted { $0.used < $1.used }
        for victim in candidates {
            entries.removeValue(forKey: victim.lookup)
            storedBytes = max(0, storedBytes - victim.bytes)
            victim.state = .abandoned
            if entries.count <= targetEntries && storedBytes <= targetBytes { break }
        }
    }

    enum TakeResult {
        case miss(detachedWaiters: [Waiter])
        case finished(image: TextRasterImage, waiters: [Waiter], entryKey: TextRasterKey, waited: Bool)
        case attached
        case waitRunning(Entry)
    }

    /// Attempts to claim a finished entry, attach a non-urgent waiter, abandon
    /// an unstarted entry on urgent demand, or identify a running entry to wait on.
    func probe(lookup: LookupKey, key: TextRasterKey, node: NodeView, namespace: Int,
               firstPixels: Bool, priority: Operation.QueuePriority) -> TakeResult {
        var cancelOp: Operation?
        var promoteOp: (Operation, Operation.QueuePriority)?
        let result: TakeResult = lock.withLock {
            guard !entries.isEmpty, let entry = entries[lookup] else { return .miss(detachedWaiters: []) }
            switch entry.state {
            case .finished(let image):
                guard let image, entry.key.serves(key, ink: image.ink, shadows: image.shadows) else {
                    return .miss(detachedWaiters: [])
                }
                entry.state = .consumed
                entries.removeValue(forKey: lookup)
                storedBytes = max(0, storedBytes - entry.bytes)
                let waiters = entry.waiters
                entry.waiters.removeAll()
                #if DEBUG
                stats.hits += 1
                #endif
                return .finished(image: image, waiters: waiters, entryKey: entry.key, waited: false)
            case .running:
                if firstPixels {
                    entry.urgentWaiters += 1
                    return .waitRunning(entry)
                }
                entry.waiters.append(Waiter(node: node, key: key, namespace: namespace, incarnation: node.incarnation))
                #if DEBUG
                stats.attachedWaiters += 1
                #endif
                return .attached
            case .queued:
                if firstPixels {
                    entry.state = .abandoned
                    entries.removeValue(forKey: lookup)
                    cancelOp = entry.operation
                    let detached = entry.waiters
                    entry.waiters.removeAll()
                    #if DEBUG
                    stats.abandonedOnUrgent += 1
                    #endif
                    return .miss(detachedWaiters: detached)
                }
                entry.waiters.append(Waiter(node: node, key: key, namespace: namespace, incarnation: node.incarnation))
                if let op = entry.operation, priority.rawValue > op.queuePriority.rawValue {
                    promoteOp = (op, priority)
                }
                #if DEBUG
                stats.attachedWaiters += 1
                #endif
                return .attached
            case .abandoned, .consumed:
                entries.removeValue(forKey: lookup)
                return .miss(detachedWaiters: [])
            }
        }
        cancelOp?.cancel()
        if let (op, prio) = promoteOp { op.queuePriority = prio }
        return result
    }

    /// Completes a bounded wait on a running entry started by `probe`.
    func finishWait(_ entry: Entry, key: TextRasterKey, completed: Bool) -> (image: TextRasterImage, waiters: [Waiter], entryKey: TextRasterKey)? {
        lock.withLock {
            entry.urgentWaiters = max(0, entry.urgentWaiters - 1)
            guard completed, token == entry.token,
                  case .finished(let image) = entry.state,
                  let image,
                  entry.key.serves(key, ink: image.ink, shadows: image.shadows) else {
                if entry.urgentWaiters == 0, entry.waiters.isEmpty, entry.bytes > Self.maxEntryBytes,
                   case .finished = entry.state, entries[entry.lookup] === entry {
                    entries.removeValue(forKey: entry.lookup)
                    storedBytes = max(0, storedBytes - entry.bytes)
                    entry.state = .abandoned
                }
                return nil
            }
            entry.state = .consumed
            if entries[entry.lookup] === entry {
                entries.removeValue(forKey: entry.lookup)
                storedBytes = max(0, storedBytes - entry.bytes)
            }
            let waiters = entry.waiters
            entry.waiters.removeAll()
            #if DEBUG
            stats.hits += 1
            stats.waitHits += 1
            #endif
            return (image, waiters, entry.key)
        }
    }

    /// Consumes a completed entry for main-thread waiter publication.
    func consumeForWaiters(_ entry: Entry) -> (image: TextRasterImage?, waiters: [Waiter])? {
        lock.withLock {
            guard token == entry.token, !entry.waiters.isEmpty, case .finished(let image) = entry.state else { return nil }
            entry.state = .consumed
            if entries[entry.lookup] === entry {
                entries.removeValue(forKey: entry.lookup)
                storedBytes = max(0, storedBytes - entry.bytes)
            }
            let waiters = entry.waiters
            entry.waiters.removeAll()
            return (image, waiters)
        }
    }

    /// Entries with attached waiters for `settleVisible`.
    func entriesWithWaiters() -> [Entry] {
        lock.withLock {
            entries.values.filter { !$0.waiters.isEmpty }
        }
    }

    /// Detaches waiters whose nodes moved past the scrollport (`abandonStale`).
    func detachStaleWaiters(passed: (NodeView) -> Bool) {
        let cleared: [NodeView] = lock.withLock {
            guard !entries.isEmpty else { return [] }
            var resetNodes: [NodeView] = []
            for entry in entries.values where !entry.waiters.isEmpty {
                entry.waiters.removeAll { waiter in
                    guard let node = waiter.node,
                          node.incarnation == waiter.incarnation,
                          node.textRasterKey == waiter.key,
                          node.textRasterNamespace == waiter.namespace else { return true }
                    if passed(node) {
                        resetNodes.append(node)
                        return true
                    }
                    return false
                }
            }
            return resetNodes
        }
        for node in cleared where !node.textRasterReady {
            node.textRasterKey = nil
        }
    }
}

extension TextRasterizer {
    func invalidatePreraster() {
        preraster.invalidate()
    }

    /// Checks `preraster` for a finished or in-flight fill raster before falling
    /// back to urgent main-thread rasterization or spawning a duplicate worker.
    func consumePreraster(_ node: NodeView, key: TextRasterKey, namespace: Int,
                          firstPixels: Bool, priority: Operation.QueuePriority,
                          pending: AnyObject?) -> Bool {
        let lookup = FillPrerasterStore.LookupKey(
            anyRoom: key.anyRoom,
            namespace: namespace,
            theme: ThemeRoles.generation,
            system: SystemColor.generation
        )
        switch preraster.probe(lookup: lookup, key: key, node: node, namespace: namespace,
                               firstPixels: firstPixels, priority: priority) {
        case .miss(let detachedWaiters):
            for waiter in detachedWaiters {
                if let waitingNode = waiter.node, waitingNode !== node,
                   waitingNode.incarnation == waiter.incarnation, !waitingNode.textRasterReady {
                    waitingNode.textRasterKey = nil
                }
            }
            return false
        case .attached:
            abandonPendingWork(pending)
            begin(node, key: key, namespace: namespace)
            return true
        case .finished(let image, let waiters, let entryKey, _):
            abandonPendingWork(pending)
            begin(node, key: key, namespace: namespace)
            deliverPrerasterImage(image, to: node, key: key, entryKey: entryKey, namespace: namespace, extraWaiters: waiters)
            return true
        case .waitRunning(let entry):
            let post = Presenter.signpostLog.signpostsEnabled ? Presenter.signposts.beginInterval("text-raster-wait") : nil
            let diagnostic = TextRenderMetrics.shared.begin()
            let done = entry.group.wait(timeout: .now() + .milliseconds(8)) == .success
            TextRenderMetrics.shared.end(diagnostic, kind: .workerWait, node: node.id, detail: done ? 1 : 0)
            if let post { Presenter.signposts.endInterval("text-raster-wait", post) }
            guard let taken = preraster.finishWait(entry, key: key, completed: done) else { return false }
            abandonPendingWork(pending)
            begin(node, key: key, namespace: namespace)
            deliverPrerasterImage(taken.image, to: node, key: key, entryKey: taken.entryKey, namespace: namespace, extraWaiters: taken.waiters)
            return true
        }
    }

    private func deliverPrerasterImage(_ raw: TextRasterImage, to node: NodeView, key: TextRasterKey,
                                       entryKey: TextRasterKey, namespace: Int, extraWaiters: [FillPrerasterStore.Waiter]) {
        let image = sharedImage(raw, for: key, namespace: namespace)
        node.showTextRaster(image, for: key)
        if entryKey.clip == nil { keep(image, for: entryKey, namespace: namespace) }
        deliverToWaiters(image, waiters: extraWaiters)
    }

    func publishPreraster(_ entry: FillPrerasterStore.Entry) {
        guard let taken = preraster.consumeForWaiters(entry) else { return }
        if let firstNode = taken.waiters.first(where: { $0.node != nil })?.node,
           firstNode.text?.namespace == entry.lookup.namespace {
            syncKeptNamespace(entry.lookup.namespace)
        }
        let image = taken.image.flatMap { sharedImage($0, for: entry.key, namespace: entry.lookup.namespace) }
        if entry.key.clip == nil { keep(image, for: entry.key, namespace: entry.lookup.namespace) }
        deliverToWaiters(image, waiters: taken.waiters)
    }

    private func deliverToWaiters(_ image: TextRasterImage?, waiters: [FillPrerasterStore.Waiter]) {
        guard !waiters.isEmpty else { return }
        for waiter in waiters {
            guard let node = waiter.node, node.incarnation == waiter.incarnation else { continue }
            guard node.text?.namespace == waiter.namespace else {
                if node.textRasterKey == waiter.key, node.textRasterNamespace == waiter.namespace, !node.textRasterReady {
                    node.invalidateText()
                }
                continue
            }
            guard node.textRasterNamespace == waiter.namespace, !node.textRasterReady else { continue }
            node.showTextRaster(image, for: waiter.key)
        }
    }

    func settlePrerasterWaiters(deadline: CFTimeInterval) -> Bool {
        let entries = preraster.entriesWithWaiters()
        guard !entries.isEmpty else { return false }
        for entry in entries {
            let left = max(0, deadline - CACurrentMediaTime())
            if entry.group.wait(timeout: .now() + left) == .success {
                publishPreraster(entry)
            }
        }
        return true
    }
}

extension Presenter {
    func dropColdTextRasters() {
        textRasters.invalidatePreraster()
    }
}

extension ExactSession {
    /// Captures the list's display and trait snapshot on main before posting an
    /// asynchronous fill (`sendFill`), or `nil` when pre-rastering is disabled
    /// or the list is not yet attached to a window.
    func fillTextPreraster(for view: UInt32) -> FillTextPreraster? {
        guard !Capture.capturing else { return nil }
        #if DEBUG
        guard presenter.textRasters.preraster.enabled else { return nil }
        #endif
        guard let listView = presenter.views[view],
              let window = listView.window,
              listView.canvasAbove == nil,
              !listView.hasDecoratedInFlowAncestor else { return nil }
        if let lines = listView.style["text_decoration_line"]?.string, !lines.isEmpty, lines != "none" {
            return nil
        }
        let traits = listView.traitCollection
        let scale = max(1, window.screen.scale)
        let dark = traits.userInterfaceStyle == .dark
        let contrast: Bool? = switch traits.accessibilityContrast {
        case .high: true
        case .normal: false
        default: nil
        }
        let effectiveContrast = contrast ?? SystemColor.highContrast
        #if os(iOS)
        let elevated = traits.userInterfaceLevel == .elevated
        #else
        let elevated = false
        #endif
        let env = FillTextEnvironment(
            scale: scale,
            dark: dark,
            effectiveContrast: effectiveContrast,
            elevated: elevated,
            painterNamespace: text.namespace,
            themeGeneration: ThemeRoles.generation,
            systemGeneration: SystemColor.generation,
            language: presenter.documentLanguage,
            defaultInk: SystemColor.canvasTextChannels(dark: dark, contrast: contrast),
            token: presenter.textRasters.preraster.currentToken(),
            rasterizer: presenter.textRasters,
            measurer: text.measuring,
            runtime: runtime
        )
        return FillTextPreraster(env)
    }

    #if DEBUG
    @discardableResult
    func prerasterFillForTests(_ batch: Batch, view: UInt32) -> Int {
        guard let preraster = fillTextPreraster(for: view) else { return 0 }
        let completion = RuntimeCompletion(lease: runtime.completionLease, batch: batch)
        return Owner.shared.sync { preraster.start(completion) }
    }
    #endif
}
#else
import ExactCore

struct FillTextPreraster {
    func start(_: RuntimeCompletion) {}
}

extension ExactSession {
    func fillTextPreraster(for _: UInt32) -> FillTextPreraster? { nil }
}

extension Presenter {
    func dropColdTextRasters() {}
}
#endif
