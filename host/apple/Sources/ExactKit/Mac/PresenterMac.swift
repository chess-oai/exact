// The AppKit presenter (LLP 1008 §5): the page's scroll view over a flipped
// document, one `NodeView` per kernel node, the host's batches applied. It
// belongs to one session (LLP 1031 D1) and reaches the session's canvases,
// web views, and menus through it.
#if os(macOS)
import AppKit
import ExactCore
import CoreText
import os

/// Which live views carry the few props the chrome passes look for.

package final class Presenter {
    var documentLanguage = ""
    var documentDirection = "ltr"
    /// Intervals a trace can lay beside its frames (Instruments' os_signpost):
    /// what the main thread spent on a list window, a batch, a text slice.
    static let signpostLog = OSLog(subsystem: "com.exact.host", category: "scroll")
    static let signposts = OSSignposter(logHandle: signpostLog)
    weak var svgFontsText: AnyObject?
    var autofocusProcessed: Set<ObjectIdentifier> = []
    /// Set the turn after the session's first activation. A booted session's autofocus waits for it.
    var launchAutofocusReleased = false
    /// What VoiceOver was told of the modal and the menus, and the menus a row of which held the focus (`tellLanding`).
    var toldModal: ObjectIdentifier?, shownMenus: [NodeView] = [], landing = VoiceOverLanding()
    let menusHeldFocus = NSHashTable<NodeView>.weakObjects()
    /// The session this presenter shows (LLP 1031 D1).
    weak package var session: ExactSession?
    var orientationLock = OrientationLock() // journaled once: the Mac has no orientation (LLP 1133.029 D12)
    /// The document: the roots live here, content-sized like a page.
    package let root = FlippedView(frame: .zero)
    /// The viewport over it: the window's content view, scrolling like a browser's.
    package let viewport = PageScrollView(frame: .zero)
    /// Whether the scrollers' clip views are a drag's destinations (`syncDragDestinations`).
    var dragDestinations = false
    /// The pasteboard types this presenter's destinations register (`syncDragDestinations`, LLP 1094.002 D4, D5)
    package var registeredDragTypes: [NSPasteboard.PasteboardType] = []
    /// The running plan's `x-exact/*` types, read once with `command("dragTypes")`
    var planDragTypes: [String]?
    /// Each node's `dropAccept` and `dropReject` as last logged, so that a bound refusal is logged once per change (LLP 1094.002 D2)
    var loggedDropRuleProps: [UInt32: (String?, String?)] = [:]
    var dragIndex = DragDestinationIndex()
    var hasRenewedLists = false
    var decoratedNodeCount = 0, accentNodeCount = 0, symbolNodeCount = 0
    package var views: [UInt32: NodeView] = [:]
    /// The page viewport's programmatic element reveal, while AppKit owns its interpolation.
    var pageElementAnimation: UUID?
    var fragmentHeld: FragmentHold?
    var personScrolls = 0, fragmentArm: (activation: Int, scrolls: Int)?, fragmentSeen = 0 // the person's wheels and live scrolls; the activation a router change asked a fragment's scroll for and their count then, which one since cancels; the last armed (Fragment.swift)
    lazy var focusEvents = FocusEvents(self)
    var inlineOwners: [UInt32: (owner: UInt32, index: Int)] = [:]
    let svgFocus = SvgFocusRegistry()
    internal(set) package var chrome = ChromeIndex()
    /// Views leaving with their exit, by id (LLP 1063, `PresenceMac.swift`).
    package var leaving: [UInt32: Leaving] = [:]
    /// The shared elements in flight (LLP 1013.000, `FlightLink`).
    package lazy var flightHost: any FlightHosting = FlightLink.make?(self) ?? NoFlights()
    /// Views whose drawn origin a batch moved (`PixelGridMac.swift`).
    var gridMoved: [NodeView] = []
    /// A view's props were written (`NodeView.props`' own observer).
    func propsChanged(_ view: NodeView) {
        chrome.note(view.id, props: view.props)
        if !view.held { dragIndex.note(view) }
        AriaCarriers.note(view, of: self)
        if view.disabled { view.showFieldFocus(false) }
        view.syncDisabledLook()
        view.relook() // a look holds on no disabled node (LLP 1121 D8)
        settleTip(view)
    }
    /// HTML's `title`: the platform's tooltip (studio diary R24), on a box in
    /// the committed tree. An icon-only button's help tag is its label (LLP
    /// 1115 wave 1), as a toolbar item's is; settled once the batch has
    /// mounted its face.
    func settleTip(_ view: NodeView) {
        guard !view.held else { return }
        if view.isButton && !view.isNativeButton && view.props["title"] == nil && view.authoredLabel != nil { pendingTips.insert(view.id) }
        else { view.setToolTip(view.props["title"]) }
    }
    /// Custom buttons with a label and no `title`, whose help tag waits for
    /// the batch to mount their content.
    var pendingTips: Set<UInt32> = [], dirtyCursorRects: Set<UInt32> = []
    func settleTips() {
        for id in pendingTips {
            guard let view = views[id] else { continue }
            let tip = view.props["title"] ?? (view.drawnContent.isEmpty ? view.authoredLabel : nil)
            view.setToolTip(tip)
        }
        pendingTips.removeAll()
    }
    /// Views carrying an indexed prop, in id order (the passes' old order was
    /// a dictionary's, which is none).
    package func carrying(_ key: String) -> [NodeView] {
        chrome.ids(key).sorted().compactMap { views[$0] }
    }
    /// Reparenting into/out of the top layer changes text's paint/selection walk.
    func topLayerChanged() {
        selection.clear()
        selection.structureChanged()
        textViewportIndex = nil
        textWorkNeedsScan = true
        refreshVisibleText()
    }
    /// Scroll containers: the only views with a position to keep across a batch.
    var scrollers: Set<UInt32> = [], webNodes: Set<UInt32> = []
    /// Nodes carrying drag, sticky, flight, animation, table, block, SVG or canvas state.
    var subsystemTracked: Set<UInt32> = []
    let glassGroups = GlassGroups(), attachedWindows = NSHashTable<NSWindow>.weakObjects()
    /// Views with an authored offset waiting for their frames.
    var pendingScrolls: Set<UInt32> = [], scrollFitOwed: Set<UInt32> = []
    var oneAxisClips: Set<ObjectIdentifier> = []
    /// Scrollers that may owe a re-snap (`settleOwedSnaps`).
    var snapOwed: Set<UInt32> = []
    /// The batch's suppression triggers for scroll anchoring (`ScrollAnchoring.swift`).
    var anchorChanges = ScrollAnchoring.Changes()
    /// Transform and height drag handles, which the Drag module keeps.
    lazy package var drags: DragHandles = DragLink.installed?.handles(self) ?? NoDragHandles()
    lazy package var transformGeometry = TransformGeometryHost(self)
    package var videoVisibility: VideoVisibilityHost?
    lazy package var collections: any ListHosting = ListLink.make?(self) ?? NoLists()
    package lazy var stickies: any StickyHosting = StickyLink.make?(self) ?? NoStickies()
    let tableGrid = TableGrid()
    /// Heavy leaves held while their rows are far or flying (LLP 1068 §5.1).
    /// The heavy leaves' hold, when a product that makes heavy leaves is linked.
    package lazy var leaves: HeavyLeafHolding? = LeavesLink.make?(self)
    lazy package var selection = TextSelection(self)
    let textRasters = TextRasterizer()
    let restScheduler = MacRestScheduler()
    lazy var mouseSwipe = MouseSwipe(self)
    lazy var mouseLayoutPan = MouseLayoutPan(self)
    /// The mouse drags (LLP 1047.001 D4: the Drag module's, when linked).
    lazy var mouseDrags = DragLink.installed?.mouseDrags(self) ?? .none
    /// The drag out of the app (LLP 1094.000 D5), when the module is linked.
    lazy var mouseDragOut = DragOutLink.installed?.mouseDrag(self)
    lazy var mouseChain = MouseChain(self)
    /// Reordering a list's rows: the lists family's (`ReorderLink`).
    lazy package var reorders: any ReorderHosting = ReorderLink.make?(self) ?? NoReorders()
    private var scrollObserver: NSObjectProtocol?
    var visibleText: [UInt32: NSRect] = [:]
    /// Paragraphs that may need rasterization or band admission (`refreshOwedText`).
    var textWorkOwed = Set<UInt32>()
    var textWorkNeedsScan = false
    /// The text namespace the paragraphs were last drawn in (`reconcileTextNamespace`).
    var textNamespace: Int?
    var textViewportIndex: TextViewportIndex?
    /// The native menu arm (LLP 1021 D3).
    package lazy var menus = MenuHost(presenter: self)
    package lazy var dialogs = DialogHost(self)
    /// Subtrees shown in a native container's view (LLP 1115.002 D8.2).
    package lazy var blocks = BlockHost(self)
    /// The kernel's reach and scroll terms (LLP 1123 D13, D14).
    package lazy var ownerTerms = OwnerTermsMac(self)
    /// Lists whose rows a table holds (LLP 1115.002 D5, stage 3a).
    package lazy var tables = TableHost(self)
    lazy var dataTables = DataTableHost(self)
    package lazy var alerts = AlertHost(self)
    lazy package var navigation: any NavigationHosting = NavigationLink.make?(self) ?? NoNavigation(self)
    package lazy var inputGates = InputGates(self)
    lazy var backSwipe: any BackSwiping = NavigationLink.makeBackSwipe?(self) ?? NoBackSwipe()
    /// SVG scenes (LLP 1055 D4), when the app links SVG.
    let svg = SvgLink.make?()
    /// Boxes' CSS animations (LLP 1055 D7).
    let boxAnimations: any BoxAnimating = AnimationLink.make?() ?? NoBoxAnimations()
    /// Boxes under CSS `filter`, drawn again after each batch (LLP 1055.000 D14).
    let boxFilters = BoxFilterLink.makeSet?()
    package let canvas2d: Canvas2DCanvases = SurfacesLink.installed?.canvas2D() ?? NoCanvas2D()
    package lazy var segments: any SegmentHosting = ControlLink.makeSegments?(self) ?? NoSegments()
    package lazy var controls = ControlHost(self)
    package lazy var fieldSelections = FieldSelections(self)
    /// The one editor every `input`'s field of this session edits in (`FieldEditor`).
    lazy var fieldEditor = FieldEditor.make()
    /// Nodes marked `hatch="word"` (LLP 1075.003.000).
    package internal(set) lazy var elements: any ElementHatching = NativeModuleLink.makeElements?(self) ?? NoElementHatches()
    package lazy var shortcuts = ShortcutHost(presenter: self)
    package lazy var toolbar = WindowToolbarHost(self)
    package lazy var titleBarRegions = TitleBarRegionsHost(self)
    /// What native presentations cover of boxes (LLP 1115.002 D8.1, CoversMac.swift).
    package lazy var covers = HostCovers(self)
    lazy var statusItems = StatusItemHost(self)
    package var onCovers: (([(UInt32, HostCover?)]) -> Void)?
    /// The border box a person dragged a box's `resize` grip to; nil keeps an axis (ResizeGrip.swift).
    var onResizeBox: ((UInt32, CGFloat?, CGFloat?) -> Void)?
    /// The root tab bar as the window's sidebar (LLP 1115.002 D3).
    package lazy var sidebar: any SidebarHosting = NavigationLink.makeSidebar?(self) ?? NoSidebar(self)
    /// Each navigation root's tabs, as the last batch to say them gave them (`takeRootTabs`).
    package var rootTabs: [UInt32: RootTabs] = [:]
    package var routeInspectors: [UInt32: RouteInspector] = [:]
    /// The head's title goes to the window the app attached, through the
    /// toolbar host that already owns its title (LLP 1048.003 D1).
    func headTitle(_ title: String?) { toolbar.headTitle(title) }
    /// `head edited` (LLP 1069.010 D6): the window's edited mark.
    func headEdited(_ edited: Bool) { toolbar.headEdited(edited) }
    /// The first root's `viewportFit` prop (`"cover"` or nothing), as of the
    /// last batch; `onViewportFit` fires when it changes. macOS maps `cover`
    /// to a full-size-content window (the titlebar overlays the viewport;
    /// its height is `safe-area-inset-top`). @ref LLP 1008 §9
    private(set) package var viewportFit: String?
    var onViewportFit: (() -> Void)?
    /// The safe-area insets the kernel was given (the titlebar under `viewport-fit=cover`, zero
    /// when the viewport is the content view below it) and its layout regions (LLP 1123 D10,
    /// `nil` for none). Reported to the agent as `env`.
    var insets = NSEdgeInsetsZero, regions: [CGFloat]?
    /// The title-bar area the kernel was given (`TitleBarAreaMac`): x, y, width, height, `nil` for none.
    var titlebarArea: [CGFloat]?
    /// The posture and the viewport segments last told (LLP 1078 D5): flat, unless an agent preferred otherwise.
    var fold = ViewportFold.flat

    init() {
        textRasters.slotFreed = { [weak self] in self?.requestTextPublication() }
        viewport.permitsDocumentPrefit = { [weak self] in
            guard let self else { return false }
            return !self.applying && !self.resetting
        }
        viewport.pressedGround = { [weak self] in self?.selection.clear() }
        viewport.personScrolled = { [weak self] in self?.personScrolls += 1 }
        viewport.pointerTracking = { [weak self] event in self?.trackPointer(event) }
        viewport.lostKey = { [weak self] in self?.windowLostKey() }
        // The window server moves the window by a drag from a box the page paints under the title bar.
        // The box stays under the pointer, so the release would land inside it and press it (LLP 1039 D8).
        viewport.windowMoved = { [weak self] in self?.endPresses(in: self?.viewport.window) }
        viewport.modalAccessibilityChildren = { [weak self] in
            self?.macModalAccessibilityChildren
        }
        viewport.documentView = root
        viewport.hasVerticalScroller = true
        viewport.hasHorizontalScroller = true
        viewport.autohidesScrollers = true
        viewport.automaticallyAdjustsContentInsets = false
        viewport.contentInsets = NSEdgeInsetsZero
        viewport.drawsBackground = true
        // LLP 1115 D2: an unset page background is the platform's window
        // background, which follows Dark Mode, never a fixed white.
        viewport.backgroundColor = .windowBackgroundColor
        viewport.contentView.postsBoundsChangedNotifications = true
        // LLP 1050.000 stage 1: a collection reports its travel and builds
        // ahead in the pump's slices.
        collections.motion = { [unowned self] id in
            // A smooth correction's animation is not the reader's travel.
            if collections.animating.contains(id) { return nil }
            let velocity = listVelocity(id)
            return velocity == 0 ? nil : velocity
        }
        // A slice's own continuation waits for the next frame's link.
        collections.requestFill = { [unowned self] in
            startPump()
            if !pumping { queuePostSyncSlice() }
        }
        scrollObserver = NotificationCenter.default.addObserver(forName: NSView.boundsDidChangeNotification,
            object: viewport.contentView, queue: .main) { [weak self] _ in
            if let self { let o = viewport.contentView.bounds.origin; onScrolled?(nil, Double(o.x), Double(o.y)) }
            self?.stickies.scrolled(nil); self?.scrolled(); self?.transformGeometry.changed(); self?.videoVisibility?.changed(); self?.tipsScrolled() }
    }

    deinit {
        if let scrollObserver { NotificationCenter.default.removeObserver(scrollObserver) }
        pumpLink?.invalidate()
        hoverLink?.invalidate()
        followLink?.invalidate()
        followWake.cancel()
        restScheduler.cancel()
    }

    /// How far past its visible part a paragraph's text is painted, and how
    /// close to that painted edge the visible part may come before the band
    /// is painted again.
    ///
    /// AppKit scrolls a contained list on its own thread and the main thread
    /// follows (LLP 1044 F3), so whatever scrolls into view must already be
    /// painted: a strip painted when it is exposed is a strip shown blank
    /// first. Text is therefore painted for a band around the scrollport —
    /// never for a whole long document, which layer-backed AppKit would
    /// otherwise repaint offscreen — and a paragraph inside its band is only
    /// composited. Bands are admitted a few per frame by `pump`, nearest
    /// first, so mounting a row and rasterizing its text are different
    /// frames; only text already visible is painted at once.
    static let textBandReach: CGFloat = 1400
    static let textBandSlack: CGFloat = 500
    /// Paragraphs admitted to painting per pump slice, beyond the urgent ones.
    static let textBandsPerSlice = 2
    /// How far from the scrollport a paragraph's text is rasterized, and how
    /// many rasters one pump slice may ask a worker for. Asking costs the main
    /// thread a cached layout and an attributed string; the pixels are the
    /// worker's (TextRasterMac.swift).
    static let textRasterReach: CGFloat = 1600
    static let textRastersPerSlice = 6

    func textBand(_ node: NodeView, reach: CGFloat) -> NSRect {
        guard let document = node.enclosingScrollView?.documentView else { return node.bounds }
        return node.convert(document.visibleRect, from: document)
            .insetBy(dx: -reach, dy: -reach).intersection(node.bounds)
    }

    /// A paragraph's own visibleRect can include AppKit's overdraw. Urgency
    /// follows the scroll document's clipped viewport instead.
    func textIsVisible(_ node: NodeView) -> Bool { !textScrollportRect(node).isEmpty }
    func textScrollportRect(_ node: NodeView) -> NSRect { textBand(node, reach: 0) }

    /// The part of a paragraph whose text is painted: its band. A paragraph
    /// with none paints no text until it is admitted — unless it is on screen.
    func textVisibleRect(_ node: NodeView) -> NSRect {
        if node.textRasterUsesStrips { return textScrollportRect(node) }
        if let band = visibleText[node.id] { return band }
        guard textIsVisible(node) else { return .zero }
        let band = textBand(node, reach: Self.textBandReach)
        visibleText[node.id] = band
        return band
    }

    /// Bring bands up to date. Visible paragraphs always; others up to
    /// `limit` of them (nil: all). True when work needs another frame;
    /// worker completion requests its own pass, including refused admissions.
    @discardableResult
    func refreshVisibleText(limit: Int? = nil, afterFrame: Bool = false) -> Bool {
        // Bounds notifications can arrive while a batch is still changing the
        // hierarchy. Query its final geometry once the outermost batch ends.
        guard !applying else { return false }
        reconcileTextNamespace()
        if let fast = refreshOwedText(limit: limit, inScrollCallback: inScrollCallback) { return fast }
        if textViewportIndex == nil { textViewportIndex = TextViewportIndex(selection.shownParagraphs) }
        var next: [UInt32: NSRect] = [:]
        var waiting: [(CGFloat, NodeView)] = []
        var rasters: [NodeView] = []
        // The backing-store band lies inside the raster reach, so both use the same distance order.
        let ranked = textViewportIndex!.candidates(reach: Self.textRasterReach)
        let candidates = ranked.map(\.node)
        var readersDeferred = false
        for node in candidates {
            node.readerParagraph?.update(node, afterFrame: afterFrame)
            readersDeferred = readersDeferred || node.readerParagraph?.waitingForPixels == true
        }
        let replacementsDeferred = !inScrollCallback && textRasters.replaceVisible(candidates, wait: sliceBudget)
        var rastersDeferred = false
        var drawn = Set<ObjectIdentifier>() // owed pixels that AppKit draws: `rastersText` is asked once a pass
        for node in candidates where node.needsTextRaster {
            guard node.rastersText else { drawn.insert(ObjectIdentifier(node)); continue }
            // On screen without pixels: now. Otherwise nearest first, a few a slice.
            if textIsVisible(node) {
                if inScrollCallback {
                    // AppKit paints these first pixels in updateLayer, outside
                    // its scroll synchronizer but before the display commit.
                    node.needsDisplay = true
                    rastersDeferred = true
                } else { textRasters.ensure(node, urgent: true) }
            } else { rasters.append(node) }
        }
        var rasterBudget = limit.map { $0 == 0 ? 0 : Self.textRastersPerSlice } ?? rasters.count
        for node in rasters {
            guard rasterBudget > 0 else { rastersDeferred = true; break }
            // A refusal waits for slotFreed, leaving the slice for ready work.
            if textRasters.ensure(node, urgent: false) { rasterBudget -= 1 }
        }
        // Region readers own their pixel bands and publish positioned layers.
        // The ordinary backing-store band must not invalidate them a second time.
        for (_, node) in ranked.prefix(while: { $0.distance < Self.textBandSlack })
            where node.needsTextRaster && (drawn.contains(ObjectIdentifier(node)) || !node.rastersText) && node.readerParagraph == nil && !node.textIsSmall {
            let want = textBand(node, reach: Self.textBandSlack)
            guard !want.isEmpty else { continue }
            let old = visibleText[node.id]
            if let old, old.contains(want) { next[node.id] = old; continue }
            let shown = textBand(node, reach: 0)
            if !shown.isEmpty, old.map({ !$0.contains(shown) }) ?? true {
                next[node.id] = admit(node, after: old)
            } else {
                if let old { next[node.id] = old }
                // Nearest the scrollport first: `want` is what is within slack.
                waiting.append((want.height * want.width, node))
            }
        }
        waiting.sort { $0.0 > $1.0 }
        var left = limit ?? waiting.count
        var deferred = false
        for (_, node) in waiting {
            guard left > 0 else { deferred = true; break }
            left -= 1
            next[node.id] = admit(node, after: visibleText[node.id])
        }
        visibleText = next
        if textWorkNeedsScan || textWorkOwed.count > 24 {
            textWorkNeedsScan = false
            textWorkOwed = Set(selection.shownParagraphs.compactMap { node in
                node.needsTextRaster && (!node.textIsSmall || node.canvasAbove != nil || !node.hasLayoutBox) ? node.id : nil
            })
        }
        return deferred || rastersDeferred || replacementsDeferred || readersDeferred
    }

    func admit(_ node: NodeView, after old: NSRect?) -> NSRect {
        let band = textBand(node, reach: Self.textBandReach)
        for exposed in Self.exposedTextRects(band, after: old) { node.setNeedsDisplay(exposed) }
        return band
    }

    // MARK: The pump — list fill and text admission, a slice per frame

    private var pumpLink: CADisplayLink?
    var asksForFrames: Bool { pumpLink != nil }
    private let pumpTarget = PumpTarget()
    private var inScrollCallback = false
    var textPending = false
    private var pumping = false
    private var pumpSchedule = PumpSchedule()
    private var pumpScreen: UInt32?
    var refreshInterval: TimeInterval { pumpSchedule.refreshInterval }
    static func listSliceBudget(_ interval: TimeInterval) -> TimeInterval {
        min(0.004, max(0.001, interval * 0.24))
    }
    var sliceBudget: TimeInterval { Self.listSliceBudget(refreshInterval) }
    var listFillCosts: [UInt32: ListFillCost] = [:]
    struct ListTravel {
        var top: CGFloat, time: TimeInterval, velocity: Double = 0, step: Double = 0
    }
    #if DEBUG
    var listClock: () -> TimeInterval = CACurrentMediaTime
    #else
    @inline(__always) private func listClock() -> TimeInterval { CACurrentMediaTime() }
    #endif
    var listTravel: [UInt32: ListTravel] = [:]
    package func listVelocity(_ id: UInt32) -> Double {
        guard !ExactEnv.agentFreezes, let travel = listTravel[id],
              listClock() - travel.time < 0.15 else { return 0 }
        return travel.velocity
    }
    private func sampleListTravel(only: UInt32? = nil) {
        let now = listClock()
        for (id, list) in listViews where only == nil || only == id {
            guard let scroll = list.scroll else { continue }
            // Animating to a smooth correction: no travel, and none read
            // across the animation once it lands.
            if collections.animating.contains(id) { listTravel[id] = nil; continue }
            let port = scroll.contentView.bounds
            // Along the list's own axis (LLP 1070 H3): a row list travels on x.
            let horizontal = collections.snapshot(id)?.horizontal == true
            let at = horizontal ? port.minX : port.minY
            let length = horizontal ? port.width : port.height
            var travel = listTravel[id] ?? ListTravel(top: at, time: now)
            // Elastic overscroll past either end returns to the edge it left:
            // neither the bounce nor the frame that lands back on the edge
            // is travel for the fill to lead.
            if scroll.documentView != nil {
                let r = scroll.scrollRange
                let first = horizontal ? r.minX : r.minY, last = horizontal ? r.maxX : r.maxY
                if at < first - 0.5 || at > last + 0.5 || travel.top < first - 0.5 || travel.top > last + 0.5 {
                    listTravel[id] = ListTravel(top: at, time: now)
                    continue
                }
            }
            let delta = at - travel.top, elapsed = now - travel.time
            // A step longer than the port that the travel so far doesn't
            // predict is a jump, not travel (as ScrollPumpIOS.sample).
            let predicted = CGFloat((travel.velocity != 0 ? travel.velocity : travel.step) * max(elapsed, 0))
            if abs(delta) > length && abs(delta - predicted) > length {
                listTravel[id] = ListTravel(top: at, time: now, step: elapsed > 0 ? Double(delta) / max(elapsed, refreshInterval / 2) : 0)
                continue
            }
            if delta != 0, elapsed > 0 {
                let speed = Double(delta) / max(elapsed, refreshInterval / 2)
                travel.velocity = elapsed > 0.15 || speed * travel.velocity <= 0
                    ? speed : travel.velocity * 0.5 + speed * 0.5
                travel.top = at; travel.time = now
            }
            listTravel[id] = travel
        }
    }
    /// A collection's clip view moved (`NodeView.clipScrolled`): its travel
    /// first, so the rescue or the slice that follows leads the right way.
    func collectionScrolled(_ id: UInt32) {
        // A correction's move is not the reader's travel (LLP 1070.000 §2.5).
        if collections.owns(id), !collections.correcting { sampleListTravel(only: id) }
        collections.changed(id, user: true)
    }

    /// Build each owed collection's rows for this slice: as many as its
    /// measured per-row cost fits, at least one, and at least what the next
    /// two frames of travel uncover, so the scroll callback that follows
    /// finds them built (LLP 1050.000 stage 1; the iOS `ScrollPump`'s rule).
    private func fillCollections(deadline: TimeInterval) {
        for id in collections.fillPending.sorted() where !collections.ancestorMoving(id) {
            let started = CACurrentMediaTime()
            let fits = (listFillCosts[id] ?? ListFillCost()).rows(within: deadline - started)
            let needed = collections.rowsToCover(id, ahead: CGFloat(listVelocity(id) * leadTime(id)))
            let limit = max(1, fits, needed)
            let created = collections.fillSlice(id, limit: limit)
            listFillCosts[id, default: ListFillCost()].record(seconds: CACurrentMediaTime() - started, rows: created, requested: limit)
        }
    }

    /// A scroll container moved. Nothing here may take long: AppKit is inside
    /// its scroll synchronizer, and the scrolling thread is waiting on it.
    func scrolled(id: UInt32? = nil) {
        restScheduler.noteActivity(presenter: self)
        ImageLink.pixelated?.refresh(in: self)
        ImageLink.animated?.poke()
        followPointerAfterScroll()
        FileDrag.owe() // a scroll moves what is under a drag: each of its frames looks again (LLP 1094.000 D18)
        guard !applying, !inScrollCallback else { return }
        menus.layout()
        inScrollCallback = true
        defer { inScrollCallback = false }
        let post = Self.signposts.beginInterval("scrolled"), phase = HostPhases.shared.begin(.scroll)
        defer { Self.signposts.endInterval("scrolled", post); HostPhases.shared.end(phase) }
        // Most ticks move inside the band the mounted rows already cover: then
        // there is nothing to report, and nothing here reads or writes the
        // scroll view again until AppKit next calls in.
        if let id {
            if listViews[id] != nil, !collections.owns(id) { sampleListTravel(only: id) }
        } else {
            sampleListTravel()
        }
        leaves?.scrolled()
        // Only what is already on screen without paint; the rest is pumped.
        textPending = refreshVisibleText(limit: 0) || textPending
        if textPending {
            startPump()
            queuePostSyncSlice()
        }
    }

    private func queuePostSyncSlice() {
        guard !ExactEnv.agentFreezes,
              let token = pumpSchedule.queuePostSync(at: CACurrentMediaTime()) else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self,
                  self.pumpSchedule.takePostSync(token, at: CACurrentMediaTime()) else { return }
            self.pump()
        }
    }

    /// After a batch: paint what is visible now, admit the rest over frames.
    private func batchApplied(skipText: Bool = false) {
        // Mounting and layout already spent this frame's main-thread time.
        // Keep visible pixels urgent; prepare offscreen text in a later slice.
        // A batch applied inside `pump()` is followed immediately by the pump's text pass.
        if pumping { textPending = true; startPump() }
        else if !skipText, refreshVisibleText(limit: 0) { textPending = true; startPump() }
    }

    /// A worker freed a slot or supplied pixels, or a display pass found both
    /// workers busy: publish or admit text with the next slice.
    func requestTextPublication() {
        textPending = true
        startPump()
    }

    private func startPump() {
        // A view-bound link follows display moves. Before its first tick on a
        // new screen or after idle, seed the budget from that screen instead
        // of spending a stale 60 Hz allowance on a 120 Hz display. Ticks supply the
        // actual interval (including variable refresh), even when skipped.
        if let screen = viewport.window?.screen,
           let id = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? UInt32,
           pumpLink == nil || pumpScreen != id {
            pumpScreen = id
            pumpSchedule.updateInterval(1 / Double(max(1, screen.maximumFramesPerSecond)))
        }
        guard pumpLink == nil else { return }
        // While scrolling, the queued slice runs just after AppKit releases
        // its scroll synchronizer (LLP 1044.000 S3). Otherwise this link owns
        // idle fill and text publication, including the last pending slice
        // after a gesture ends. A timer would drift through the commit phase.
        pumpTarget.fire = { [weak self] interval in
            self?.displayPump(interval)
        }
        let link = viewport.displayLink(target: pumpTarget, selector: #selector(PumpTarget.tick(_:)))
        link.add(to: .main, forMode: .common)
        pumpLink = link
    }

    func displayPump(_ interval: TimeInterval) {
        guard pumpSchedule.takeDisplayLink(interval: interval, at: CACurrentMediaTime()) else { return }
        pump()
    }

    func stopPump() {
        pumpSchedule.cancel()
        pumpLink?.invalidate()
        pumpLink = nil
    }

    /// Everything the pump owes, now. The agent's wheel is synchronous — it
    /// reads the tree right after — and so is anything that must not observe
    /// a half-filled window (LLP 1012: an agent never waits).
    package func settlePump() {
        pumpSchedule.cancel()
        // The agent reads the tree right after: every held leaf is made (LLP 1068 §5.1).
        leaves?.settle()
        // Match the previous bounded native-feedback depth while keeping
        // background admission out of this synchronous agent boundary.
        for _ in 0..<8 {
            collections.settle()
            guard !collections.fillPending.isEmpty else { break }
            for id in collections.fillPending.sorted() { collections.fillSlice(id, limit: UInt32.max - 1) }
        }
        collections.settle()
        refreshVisibleText()
        textPending = false
        if !collections.fillPending.isEmpty { startPump() } else { stopPump() }
    }

    /// The refresh interval sets the deadline. A report sizes its overscan from
    /// measured row cost, reserving the shared finalization pass. A fill can
    /// briefly grow the lead while still losing ground over two frames: keep
    /// filling during travel, and admit text after it instead of alternating.
    func pump() {
        pumping = true
        defer { pumping = false }
        if !collections.fillPending.isEmpty {
            let post = Self.signposts.beginInterval("pump-collection")
            HostPhases.shared.measure(.rows) { fillCollections(deadline: CACurrentMediaTime() + sliceBudget) }
            Self.signposts.endInterval("pump-collection", post)
        }
        if textPending {
            let post = Self.signposts.beginInterval("pump-text")
            textPending = HostPhases.shared.measure(.text) { refreshVisibleText(limit: Self.textBandsPerSlice, afterFrame: true) }
            Self.signposts.endInterval("pump-text", post)
        }
        if !textPending && collections.fillPending.isEmpty { stopPump() }
    }

    /// Scrolling exposes strips of an existing backing store. Repainting the
    /// overlapping area redraws every visible glyph on every scroll tick.
    /// Content/style changes still invalidate through the node's normal path.
    static func exposedTextRects(_ rect: NSRect, after previous: NSRect?) -> [NSRect] {
        guard !rect.isEmpty else { return [] }
        guard let previous else { return [rect] }
        let overlap = rect.intersection(previous)
        guard !overlap.isEmpty else { return [rect] }
        return [
            NSRect(x: rect.minX, y: rect.minY, width: rect.width, height: overlap.minY - rect.minY),
            NSRect(x: rect.minX, y: overlap.maxY, width: rect.width, height: rect.maxY - overlap.maxY),
            NSRect(x: rect.minX, y: overlap.minY, width: overlap.minX - rect.minX, height: overlap.height),
            NSRect(x: overlap.maxX, y: overlap.minY, width: rect.maxX - overlap.maxX, height: overlap.height),
        ].filter { !$0.isEmpty }
    }

    /// The viewport's size in CSS px, its points over the page zoom
    /// (ZoomMac.swift): what the kernel lays out under.
    var viewportSize: CGSize {
        let size = viewport.contentSize, zoom = viewport.magnification
        return CGSize(width: size.width / zoom, height: size.height / zoom)
    }
    /// The first root's frame size, zero before the first batch.
    var rootSize: CGSize { root.subviews.first?.frame.size ?? .zero }
    /// The page's canvas colour as the viewport draws it: the first root's
    /// opaque background, the window background when unset, and clear when
    /// the root's is translucent, which the viewport leaves undrawn.
    package var pageBackground: NSColor { viewport.drawsBackground ? viewport.backgroundColor : .clear }
    /// What covers the page where a route paints no ground of its own: the
    /// canvas, or the window background behind a translucent one.
    package var opaqueGround: NSColor { viewport.drawsBackground ? viewport.backgroundColor : .windowBackgroundColor }

    /// The page's canvas: the first root's background, else the theme's, else
    /// the platform's (LLP 1115 D2).
    func canvasColor() -> NSColor {
        let ground = ThemeRoles.color("background", in: root) ?? ThemeRoles.color("Canvas", in: root, or: root.window is RoutePanel ? .clear : .windowBackgroundColor)
        return (root.subviews.first as? NodeView)?.color("background_color", ground) ?? ground
    }

    /// The viewport draws the canvas only where it is opaque. A translucent
    /// one draws nothing, so what is behind the view shows through: the
    /// window's background in the app's own window, and the containing
    /// app's views behind an embedded `ExactView` (LLP 1031 D3). With
    /// `drawsBackground` on, AppKit takes the scroll view for opaque and
    /// backs it with the window background whatever the colour's alpha.
    func paintCanvas(_ color: NSColor) {
        var alpha: CGFloat = 1
        viewport.effectiveAppearance.performAsCurrentDrawingAppearance { alpha = color.alphaComponent }
        let draws = alpha >= 1
        guard viewport.backgroundColor != color || viewport.drawsBackground != draws else { return }
        viewport.backgroundColor = color
        viewport.drawsBackground = draws
        navigation.groundChanged()
    }

    /// An asset's bytes changed (LLP 1030 D10): every image showing it loads
    /// it again — the old picture stays until the new one is decoded, as a
    /// browser keeps the old `src`.
    func assetChanged(_ name: String) {
        session?.rasters?.invalidate(name)
        for v in views.values where v.kind == "image" && v.imageSource == name { v.loadImage(name) }
    }

    /// Run `body` with `resetting` set (see `PresenterResetMac.swift`).
    func whileResetting(_ body: () -> Void) {
        resetting = true // (from its first teardown: a view it removes may end an edit)
        defer { resetting = false }
        body()
    }

    /// Size the document to its roots, never smaller than the viewport.
    func fitDocument() {
        viewport.invalidateDocumentFit()
        var size = viewportSize
        for r in root.subviews {
            let reach = (r as? NodeView)?.documentReach(in: root) ?? r.frame
            guard !reach.isNull else { continue }
            size.width = max(size.width, reach.maxX)
            size.height = max(size.height, reach.maxY)
        }
        if root.frame.size != size { root.frame = NSRect(origin: .zero, size: size) }
        // The document just changed size; whether the page can scroll — and
        // so whether it may bounce — changed with it.
        viewport.syncElasticity()
        viewport.acceptDocumentFit()
    }
    package var onPress, onClose, onCancel: ((UInt32) -> Void)?
    var onChange: ((UInt32, String) -> Void)?
    /// Images' intrinsic sizes, several at once under one layout.
    package internal(set) var onIntrinsic: (([(UInt32, CGSize?)]) -> Void)?
    /// A capability an action called (LLP 1005 §3), after its commit.
    var onCommand: ((String, [Any], UInt32?) -> Void)?
    /// A `key` handler called `preventDefault()` (`keyDown(at:_:)`, KeyEvents.swift).
    var defaultPrevented = false
    /// The last wheel or magnify event and whether a `wheel` handler
    /// prevented it: every view it passes up asks once (MouseEventsMac.swift).
    var lastWheel: (NSEvent, Bool)?
    /// The secondary click whose authored `contextmenu` ran without calling
    /// `preventDefault()` on a node with no `contextPopover`: passing views
    /// skip authored `contextmenu` and expose their own menus (MouseEventsMac.swift).
    weak var unpreventedContextEvent: NSEvent?
    /// A `key` handler called `stopPropagation()` (`keyDown(at:_:)`, KeyEvents.swift).
    var propagationStopped = false
    /// The ⌘ chord that last ended a composition (`endComposition`, KeyEvents.swift).
    var composedChord: NSEvent?

    lazy var popoverEvents = PopoverEvents(self)

    /// The events beyond press and change (LLP 1005 §3).
    var onHover: ((UInt32, Bool) -> Void)?
    var onFocus, onBlur: ((UInt32) -> Void)?
    /// A `key` or `keyup` (`KeyPress.up`) at a node (KeyEvents.swift).
    var onKey: ((UInt32, KeyPress) -> Void)?
    var onClipboard: ((UInt32, UInt32, String) -> Void)?
    /// A `drop` (kind 38) with its line at a node: whether the runner took it (`drop(_:_:settled:)`).
    var onDrop: ((UInt32, String) -> Bool)?
    /// A `text`'s part of the selection changed: its text and source offsets.
    var onSelectionChange: ((UInt32, String, Int, Int, [CGRect]) -> Void)?
    var onDblclick: ((UInt32) -> Void)?
    /// The primary button went down on a node (`true`) or came up (LLP 1005 §3).
    var onPointer: ((UInt32, PointerKind, PointerSample) -> Void)?
    /// The innermost node hearing a pointer event that the button went down on, until it comes up: it hears the drags.
    var pointerHeld: UInt32?
    /// The nodes from it up that hear `pointerdown` or `pointerup`, innermost first: each hears the up (LLP 1005 §3).
    var pointerPath: [UInt32] = []
    /// The last input was a pointer's press, not a key: a focus it, or a
    /// handler it ran, moves shows no ring (`:focus-visible`, `FocusMac.swift`).
    var focusByPointer = false
    /// The view AppKit sends the held button's drags and up to: the one it
    /// went down on, perhaps a child of the held node, kept in the window
    /// until the button comes up even if a batch removes it (`MouseChainMac`).
    package internal(set) var pointerSource: NodeView?
    /// The held pointer's last position, including when Escape ends its contact.
    var pointerDrag: NSEvent?
    /// Each node's latest free move, in the order the pointer reached them,
    /// sent at the next display frame or before a button goes down or up
    /// (`hoverMoved`).
    var hoverMoves: [(UInt32, PointerSample)] = []
    var hoverLink: CADisplayLink?
    let hoverTarget = PumpTarget()
    /// The next display frame's hit-test of a resting pointer the layout or
    /// a scroll moved content under (`followPointer`); one a frame.
    var followLink: CADisplayLink?
    let followTarget = PumpTarget()
    /// A scroll's hit-test, waiting for the scroll to rest (`followPointerAfterScroll`).
    var scrollRestFollow: DispatchWorkItem?
    /// One-shot timer waiting for a delayed hit-geometry SVG animation to start.
    /// Reusable one-shot timer waiting for a delayed SVG hit animation to begin.
    let followWake = WakeTimer()
    /// Where the agent's pointer rests, in window points (its last `tap …
    /// hover`); under the agent it stands for the system cursor.
    var agentPointer: NSPoint? {
        didSet { if agentPointer == nil { agentPointerWindow = nil } }
    }
    /// The hosted window `agentPointer` belongs to (nil defaults to `viewport.window`).
    weak var agentPointerWindow: NSWindow?
    /// The last hosted window that received a real pointer move/enter.
    weak var pointerWindow: NSWindow?
    var onSwiperight: ((UInt32) -> Void)?
    /// Pull-to-refresh is UIKit's; AppKit has no such control, so this never fires.
    var onRefresh: ((UInt32) -> Void)?
    var onPan: ((UInt32, Double, Double) -> Void)?
    /// A pan that began ended (LLP 1057 §10.6); the tracker below measures
    /// where the platform gives no velocity (LLP 1057.001 §3).
    var onPanRelease: ((UInt32, Double, Double) -> Void)?
    var onPanSample: ((Bool, Double, Double, Double) -> Void)?
    var panVelocity: ((Double) -> (Double, Double))?
    /// A scroller with a `scroll` handler moved: left, top, then its
    /// `scrollWidth`, `scrollHeight`, `clientWidth`, `clientHeight`.
    var onScroll: ((UInt32, [Double]) -> Void)?
    var onScrollend: ((UInt32) -> Void)?
    var onScrollDrag: ((UInt32, (velocity: CGPoint, target: CGPoint?)?) -> Void)? // a drag began (nil) or let go
    /// A scroller (nil: the page) moved, handler or not: `frame()` reads
    /// boxes where the viewer sees them (LLP 1051.000 D1).
    var onScrolled: ((UInt32?, Double, Double) -> Void)?
    var onListIndex: ((UInt32, String) -> Int?)?
    var onListText: ((UInt32, (String, Int, Int, Bool?)?, (String, Int, Int, Bool?)?) -> String)?
    var listViews: [UInt32: NodeView] = [:]
    /// Views this batch renewed for another list item (RenewMac.swift), and the accessibility watch that allows it.
    var renewing = Set<UInt32>(), rowReuseWatch: [NSKeyValueObservation] = []

    /// Everything kept for `id`, out of the maps (not out of the window);
    /// `forget` releases its resources too, as a destroy does and a leaving
    /// view (LLP 1063) does not until its exit ends.
    @discardableResult
    /// `retiring` collects the ids whose indexes a batch clears in one pass (`chrome.forget(all:)`).
    func release(_ id: UInt32, forget: Bool, retiring: UnsafeMutablePointer<Set<UInt32>>? = nil) -> NodeView? {
        if let node = views[id] { mouseChain.bubbledPress?.cancel(in: node) }
        focusEvents.removed(id)
        // A held node that goes has no handler left to hear its up.
        if pointerHeld == id { pointerHeld = nil }
        pointerPath.removeAll { $0 == id }
        mouseSwipe.retire(id)
        mouseLayoutPan.retire(id)
        mouseDrags.height.retire(id)
        mouseDrags.transform.retire(id)
        reorders.mouse.retire(id)
        session?.canvases.destroy(view: id)
        if forget {
            if hoveredSvgOwner == id { hoveredSvg = []; hoveredSvgOwner = nil }
            views[id]?.clearSvgFocus()
            svg?.forget(id)
        }
        boxAnimations.forget(id)
        canvas2d.forget(id)
        if forget { views[id]?.forget() }
        // Out of the map before out of the window: the editing-ended
        // notification removal fires finds no view to send for.
        drags.retire(id)
        session?.text.readerParagraphs.removeValue(forKey: id)
        // A view made later may have this one's identifier: its `autofocus` is its own to offer.
        if let view = views[id] { autofocusProcessed.remove(ObjectIdentifier(view)) }
        let gone = views.removeValue(forKey: id)
        if let gone { ScrollportBars.forget(gone, in: self) }
        ownerTerms.forget(id)
        if let retiring { retiring.pointee.insert(id) } else { chrome.forget(id); dragIndex.forget(id) }
        // Only a scroller reports what covers it.
        if scrollers.remove(id) != nil || gone?.scroll != nil { covers.report("scroller-\(id)", [:]) }
        webNodes.remove(id)
        pendingScrolls.remove(id); scrollFitOwed.remove(id)
        listViews.removeValue(forKey: id)
        listTravel.removeValue(forKey: id)
        listFillCosts.removeValue(forKey: id)
        subsystemTracked.remove(id)
        textWorkOwed.remove(id)
        return gone
    }
    var onSubmit: ((UInt32) -> Void)?
    var onLoad: ((UInt32) -> Void)?
    var onMessage: ((UInt32, String) -> Void)?
    /// The innermost hovered listener, with its listening ancestors below.
    weak var hovered: NodeView?
    var hoveredNodes: [NodeView] = [] // innermost first, the hit's ancestor path
    var lookHovered: [WeakNodeView] = [] // those whose `:hover` look holds (HoverMac.swift)
    weak var trackedPointerEvent: NSEvent?
    /// The canvas input the tracked move reached through the hit's ancestors.
    weak var trackedCanvas: AnyObject?
    /// Whether the pointer was last over text that shows the I-beam, the
    /// computed cursor of a hit SVG shape (when any), and the cursor this
    /// presenter last set (`pointerCursor`).
    var pointerOverText = false
    var svgCursorName: String?
    var dynamicCursor: NSCursor?
    /// The node whose key down the system's key bindings are naming, and
    /// whether the command they named was taken (`NodeView.keyCommand`).
    var keyCommand: (source: NodeView, taken: Bool)?
    var hoverTransition: UInt64 = 0
    var hoveredInline: UInt32?
    var hoveredSvg: [UInt32] = [] // innermost first, live hoverable SVG elements
    var hoveredSvgOwner: UInt32?
    var inlineHoverTransition: UInt64 = 0
    /// The modifiers held for the press being sent (its `MouseEvent`'s; gallery F20).
    var pressHeld = ""
    /// The click being sent as a press, given by the mouse paths only (`pressMount`, FocusMac.swift).
    var pressClick: NSEvent?
    /// A native button's click being sent as a press (`activateNative`): its
    /// point only, since its focus is AppKit's button's, not `pressMount`'s.
    var nativeClick: NSEvent?
    /// Where a synthetic agent inline tap landed in the window when no `NSEvent` exists.
    var pressWindowPoint: CGPoint?
    /// Explicit press input (checkbox/switch clicks or painted `NSMenu` rows); takes precedence over `activeClick`.
    var pressGivenInput: PressInput?
    private var activeClick: NSEvent? { (pressClick ?? nativeClick).flatMap { [.leftMouseDown, .leftMouseUp].contains($0.type) ? $0 : nil } }
    /// Click point in the viewport (`MouseEvent.clientX`/`clientY`, LLP 1021 D2); none for eventless presses.
    var pressPoint: CGPoint? { activeClick.map { client(NodeView.point($0, in: viewport.window)) } ?? pressWindowPoint.map(client) }
    /// Click count and device (`MouseEvent.detail`/`pointerType`); none for eventless presses.
    var pressInput: PressInput? { pressGivenInput ?? activeClick.map(NodeView.pressInput(of:)) ?? (pressWindowPoint == nil ? nil : PressInput(detail: 1, pointerType: "mouse")) }
    /// The row of the split's list the press being sent is (`press`), which its batch carries (`Batch.splitPress`).
    var pressSplitRow: (row: UInt32, list: UInt32, item: SplitItem?)?
    /// `splitList`: the split's table whose row this press is (`TableFeed.pressRow`); `outsideModal`: an app-wide menu item's (`ShortcutsMac.enabled`).
    package func press(_ id: UInt32, fromNativeMenu: Bool = false, held: String = "", bubbled: Bool = false, outsideModal: Bool = false, click: NSEvent? = nil, nativeClick: NSEvent? = nil, at: CGPoint? = nil, input: PressInput? = nil, splitList: UInt32? = nil) {
        guard let node = textHost(id), !(bubbled || outsideModal ? node.authoredInert : node.inert), !node.disabled,
              fromNativeMenu || (segments.shown(node) ?? sidebar.shows(node) ?? dataTables.shows(node) ?? !node.isHiddenOrHasHiddenAncestor) || toolbar.contains(node) else { return }
        let incarnation = node.incarnation // the app code below may renew it for another item (`still`)
        fieldSelections.flush(); commitPendingEdit() // the press no longer ends a field's editing (FocusMac.swift)
        guard node.still(incarnation) else { return }
        // A route this press brings is the row's detail (SplitMac.swift): its batch says which row it was.
        let outer = pressSplitRow
        pressSplitRow = outer ?? (splitList ?? navigation.stackSplit.paintedRowList(node)).map { (row: node.id, list: $0, item: tables.feeds[$0]?.selectionItem(forPress: node.id)) }
        defer { pressSplitRow = outer }
        let command = dialogs.command(node, fromNativeMenu: fromNativeMenu, bubbled: bubbled)
        let popover = menus.command(node, fromNativeMenu: fromNativeMenu, bubbled: bubbled)
        // A link follows its link, and one that also hides its popover (a menu's link row) hides it then
        if command == nil, popover == nil || menus.onlyHides(node), node.id == id, let url = node.defaultLink, node.activateLink(url, bubbled: bubbled) {
            popover?()
            return
        }
        // A link takes its press, whether it is followed, follows nothing or invokes: no `press` above it hears
        if node.isButton, !node.handlers.contains("press") { if node.id != id || node.defaultLink == nil { dispatchButtonAncestor(node, fromNativeMenu: fromNativeMenu, bubbled: bubbled, held: held, click: click, nativeClick: nativeClick, at: at, input: input) } }
        else if (command == nil && popover == nil) || node.handlers.contains("press") { dispatchPress(id, held: held, click: click, nativeClick: nativeClick, at: at, input: input) }
        guard node.still(incarnation) else { return }
        guard node !== menus.invocationOwner else { return }
        dialogs.command(node, fromNativeMenu: fromNativeMenu, bubbled: bubbled)?()
        menus.command(node, fromNativeMenu: fromNativeMenu, bubbled: bubbled)?()
    }
    package func change(_ id: UInt32, _ value: String) { onChange?(id, value) }
    /// A text field typed into since it took the focus: its `change` fires
    /// when the editing ends or Enter commits it, HTML's `change` (LLP
    /// 1069.001 D4); every keystroke is its `input`.
    var edited: UInt32?
    var onInput: ((UInt32, String) -> Void)?
    /// A checkbox's new state, reported as HTML's `input` then `change`.
    var onChecked: ((UInt32, Bool) -> Void)?
    func typed(_ id: UInt32, _ value: String, input: Bool) {
        edited = id
        if input { fieldSelections.input(id, value) }
    }
    package func commitEdit(_ id: UInt32, _ value: String, change: Bool) {
        guard edited == id else { return }
        edited = nil
        var value = value
        // A number input's typed value past `min` or `max` commits as the
        // bound (LLP 1116.008 D5), told as a step is: `input`, then `change`.
        if let node = views[id], let bound = node.clampTypedNumber(value) {
            value = bound
            if node.handlers.contains("input") { onInput?(id, bound) }
        }
        if change { onChange?(id, value) }
    }
    package func checked(_ id: UInt32, _ on: Bool) { onChecked?(id, on) }
    /// A select's, range's or date's new value (LLP 1069.001 D4): HTML's
    /// `input` as it moves, `change` as it is committed.
    var onControlValue: ((UInt32, String, Bool, Bool) -> Void)?
    package func controlValue(_ id: UInt32, _ value: String, input: Bool, change: Bool) { onControlValue?(id, value, input, change) }
    /// A select's options and the one it shows, read from the kernel.
    package var selectOptions: ((UInt32) -> SelectMenu)?
    var buttonFace: ((UInt32) -> ButtonFace)? { didSet { controls.facesChanged() } }

    /// An event a view reports: sent only while the presenter still has the
    /// view (the platform fires editing-ended as a destroyed field leaves the
    /// window; the browser fires no blur on removal, so neither does this
    /// host), and never while a batch is being applied — it waits for the
    /// batch to finish, then goes if its view survived it.
    package var applying = false
    package var isApplying: Bool { applying }
    /// Each painted popover's region not yet told the kernel, the latest, with the view it is for (`tellRegion`).
    var regionsUntold: [UInt32: (view: ObjectIdentifier?, block: HostBlock?)] = [:]
    /// The dev loop's status pill (DevPill.swift), while one shows.
    var devPill: PlatformView?
    /// Painted popovers' measures in their regions this batch (`placePainted`).
    var regionMeasures = PositionArea.MeasureCache()
    /// In `reset`, from its first teardown (FocusEvents keeps the focus it last reported: ResetGate).
    private(set) var resetting = false
    var pendingGeometry: (() -> Void)?
    private var drainingGeometry = false

    private func settleGeometry() {
        guard !drainingGeometry else { return }
        drainingGeometry = true
        defer { drainingGeometry = false }
        for _ in 0..<8 {
            guard let geometry = pendingGeometry else { return }
            pendingGeometry = nil
            geometry()
        }
        if pendingGeometry != nil {
            pendingGeometry = nil
            session?.log("Geometry did not settle after 8 corrections")
        }
    }

    /// Window chrome can synchronously resize ExactView while an older batch
    /// is still being installed. Commit its geometry after that batch, so the
    /// remainder cannot overwrite the newer inset/layout result.
    func deferGeometry(_ update: @escaping () -> Void) -> Bool {
        guard applying || resetting else { return false }
        pendingGeometry = update
        return true
    }
    /// Each event waiting for the batch being applied, and what to do instead when its view does not survive it.
    var waiting: [(UInt32, () -> Void, dropped: () -> Void)] = []
    var afterBatchWork: [() -> Void] = []
    /// The views a batch took out and has yet to tear down (`Teardown`).
    let teardown = Teardown()
    /// Work for after the batch being applied, or now: a hatch's act on an
    /// element never lands inside a batch (LLP 1075.003 §3.4).
    package func afterBatch(_ work: @escaping () -> Void) { if applying { afterBatchWork.append(work) } else { work() } }
    func send(_ id: UInt32, _ f: @escaping () -> Void) {
        guard !resetting, textHost(id) != nil else { return }
        if applying { waiting.append((id, f, {})) } else { f() }
    }
    package func key(_ id: UInt32, _ press: KeyPress) { send(id) { [self] in fieldSelections.flush(); onKey?(id, press) } }
    func clipboard(_ id: UInt32, _ kind: UInt32, _ text: String) { send(id) { [self] in onClipboard?(id, kind, text) } }
    func selectionChange(_ id: UInt32, _ text: String, _ start: Int, _ end: Int, rects: [CGRect] = []) { send(id) { [self] in onSelectionChange?(id, text, start, end, rects) } }
    /// A `contextmenu` with its point (10), a `wheel` (37) or a drag's event
    /// with its line (studio diary R22, R3, R19; MouseEventsMac.swift); a
    /// `drop` is `drop(_:_:settled:)` (Clipboard.swift).
    package func mouseEvent(_ id: UInt32, _ kind: UInt32, _ line: String) { send(id) { [self] in onClipboard?(id, kind, line) } }
    func dblclick(_ id: UInt32) { send(id) { [self] in onDblclick?(id) } }
    func pointer(_ id: UInt32, _ kind: PointerKind, _ sample: PointerSample) { send(id) { [self] in onPointer?(id, kind, sample) } }
    func pan(_ id: UInt32, _ dx: Double, _ dy: Double) { send(id) { [self] in onPan?(id, dx, dy) } }
    /// Once per pan that began, after its last delta; only to a node that hears it.
    func panRelease(_ id: UInt32, _ vx: Double, _ vy: Double) {
        guard views[id]?.handlers.contains("panrelease") == true else { return }
        send(id) { [self] in onPanRelease?(id, vx, vy) }
    }
    func scroll(_ id: UInt32, _ metrics: [Double]) { send(id) { [self] in onScroll?(id, metrics) } }
    func scrollend(_ id: UInt32) { send(id) { [self] in onScrollend?(id) } }
    func scrollDrag(_ id: UInt32, _ end: (velocity: CGPoint, target: CGPoint?)?) { send(id) { [self] in onScrollDrag?(id, end) } }
    package func submit(_ id: UInt32) { send(id) { [self] in onSubmit?(id) } }
    package func load(_ id: UInt32) { send(id) { [self] in onLoad?(id) } }
    package func message(_ id: UInt32, _ value: String) {
        guard let view = views[id], view.handlers.contains("message") else { return }
        send(id) { [weak self, weak view] in
            guard let self, let view, views[id] === view, view.handlers.contains("message") else { return }
            onMessage?(id, value)
        }
    }
    package func intrinsic(_ id: UInt32, _ size: CGSize?) { onIntrinsic?([(id, size)]) }
    /// Symbols report after the batch that creates them: all sizes from a turn
    /// reach the runner under one layout, as on iOS, not a layout each.
    struct QueuedIntrinsic { weak var view: NodeView?; let generation: Int; let size: CGSize? }
    var intrinsicSizes: [QueuedIntrinsic] = []
    func queueIntrinsicSize(_ view: NodeView, generation: Int, _ size: CGSize?) {
        if intrinsicSizes.isEmpty {
            DispatchQueue.main.async { [weak self] in self?.flushIntrinsicSizes() }
        }
        intrinsicSizes.append(QueuedIntrinsic(view: view, generation: generation, size: size))
    }
    private func flushIntrinsicSizes() {
        let queued = intrinsicSizes
        intrinsicSizes = []
        var latest: [UInt32: CGSize?] = [:], order: [UInt32] = []
        for entry in queued {
            guard let view = entry.view, view.loadGeneration == entry.generation,
                  views[view.id] === view else { continue }
            if latest.updateValue(entry.size, forKey: view.id) == nil { order.append(view.id) }
        }
        if !order.isEmpty { onIntrinsic?(order.map { ($0, latest[$0]!) }) }
    }

    func apply(_ batch: Batch) {
        if applySnapshots(batch) { return }
        let pressChanged = pressPaintChanges(batch)
        SheetTransitions.batchBegan()
        defer { SheetTransitions.batchEnded() }
        session?.fieldChrome.presented(batch.layoutProvisional)
        let languageChanged = takeLanguage(batch)
        defer { applyLanguage(batch, documentChanged: languageChanged); toolbar.languageApplied(batch); applyWakeLock(batch); applyOrientationLock(batch) }
        if applyPresentOnly(batch, languageChanged: languageChanged) { return }
        if let inspectors = batch.routeInspectors {
            routeInspectors = Dictionary(inspectors.map { ($0.route, $0) }, uniquingKeysWith: { first, _ in first })
        }
        takeRootTabs(batch); if let groups = batch.segmentGroups { segments.take(groups) }
        PaintOrder.begin()
        let post = Self.signpostLog.signpostsEnabled ? Self.signposts.beginInterval("apply", "\(batch.ops.count) ops") : nil
        let phase = HostPhases.shared.begin(.apply)
        defer { if let post { Self.signposts.endInterval("apply", post) }; HostPhases.shared.end(phase) }
        let keepFit = preservesDocumentFit(batch) && viewport.hasCurrentDocumentFit
        if !keepFit { viewport.invalidateDocumentFit() }
        collections.beginBatch(batch)
        let snapKinds = snapKindsBefore(batch)
        // The window's bar is read again only by a batch that touches what it read (`WindowToolbarHost.concerns`),
        // or one whose navigation pass moved what it reads (`inputsChanged`, below).
        let bar = toolbar.concerns(batch)
        if bar { toolbar.prepare() }
        anchorChanges.reset()
        // Read focus only if an ordinary scroller needs an anchor.
        lazy var anchorFocus = focusedNode
        for id in scrollers where !collections.owns(id) {
            views[id]?.captureScrollPosition(focused: anchorFocus)
        }
        if let e = batch.error { FileHandle.standardError.write(Data("exact: \(e)\n".utf8)) }
        if let text = session?.text, svgFontsText !== text {
            svgFontsText = text
            // SVG text shapes with the session's fonts (LLP 1055.000 D11).
            svg?.useFonts { [weak text] size, weight, family, italic in
                (text?.font(size: size, weight: weight, family: family, italic: italic)).map { $0 as CTFont }
            }
        }
        svg?.seek(clock: session?.clock); boxAnimations.seek(clock: session?.clock)
        let outermost = !applying
        applying = true
        reconcileTextNamespace()
        // Hatched nodes this batch destroys end first, while their views are
        // still in the window (a row's root is destroyed before its children).
        elements.begin(batch)
        // Create, frame or content ops: rows may have come or moved (`HeavyLeaves.batchApplied`).
        let moved = batch.ops.contains { [.create, .frame, .content].contains($0.op) }
        // What may now lie under a resting pointer: boxes made, moved, gone or transformed.
        let relaid = batch.ops.contains { [.create, .renew, .frame, .children, .roots, .destroy, .present, .style, .props, .rank, .sticky, .fragments, .exit, .svg, .animations].contains($0.op) }
        defer {
            collections.endBatch(); settleOwedSnaps(outermost)
            collections.observeKnobDrags()
            collections.limitPrepared()
            PaintOrder.end()
            if outermost {
                applying = false
                if collections.batchShifted { pumpSchedule.deferPostSync(at: CACurrentMediaTime()) }
                flushCursorRects()
                videoVisibility?.changed()
                let q = waiting
                waiting = []
                settleGeometry()
                for (id, f, dropped) in q { if textHost(id) != nil { f() } else { dropped() } }
                let later = afterBatchWork
                afterBatchWork = []
                later.forEach { $0() }
                batchApplied(skipText: keepFit && textViewportIndex != nil)
                if let boxFilters, !boxFilters.isEmpty { boxFilters.render() }
                ImageLink.pixelated?.refresh(in: self)
                ShadowStand.followAll()
                titleBarRegions.sync()
                leaves?.batchApplied(moved: moved)
                flushFragment()
                canvas2d.landFirstPixels { views[$0].map(textIsVisible) == true }
            }
            // Only scheduled: the hit-test is the next display frame's, and so is a drag's look after a commit (LLP 1094.000 D18).
            // While a scroll rest timer is armed and the batch only updates scroller contents, keep the hover deferred until scroll rests.
            if relaid {
                if keepFit && scrollRestFollow != nil && !ExactEnv.agentFreezes { followPointerAfterScroll() }
                else { followPointer() }
            }
            FileDrag.owe()
        }
        // No view changed: no pass over the views. A correction may have scrolled a context preview's source.
        if Self.onlySnapshots(batch) { tables.sync(batch); positionContexts(); return }
        var reparented = Set<UInt32>()
        var ariaVisibilityChanged = false
        let hasNodeAddOrRemove = batch.ops.contains { [.roots, .destroy, .create].contains($0.op) }
        let hasChildrenOp = batch.ops.contains { $0.op == .children }
        let styleOpPresent = batch.ops.contains { $0.op == .style }
        let structureChanged = hasNodeAddOrRemove || hasChildrenOp || styleOpPresent || batch.ops.contains { $0.op == .renew }
        if hasNodeAddOrRemove { selection.structureChanged() }
        // A batch carries the control state it changes (`Batch.controlReads`); one without it has its faces read again.
        if let reads = batch.controlReads { controls.took(reads) } else if batch.controls { controls.facesChanged() }
        var retired = Set<UInt32>()
        let directRetire = prepareDirectRetire(batch)
        if let directRetire { applyDirectRetire(directRetire, retiring: &retired) }
        for (opIndex, op) in batch.ops.enumerated() {
            if let directRetire, directRetire.ops[opIndex] { continue }
            let kind = op.op
            let id = op.id
            // `fieldContent` carries resolved padding the face holds (a percentage of a box that resized).
            if batch.controlReads == nil, Batch.dropsFace.contains(kind) { controls.faceChanged(id) }
            if kind == .children { touched(id, children: true) } else if kind != .roots && kind != .create { touched(id, textChanged: kind == .props || kind == .destroy || kind == .fieldContent, paintsText: op.paintsMacText || (kind == .present && op.property != "opacity" && views[id]?.gradientFixed == true)) }
            switch kind {
            case .transformDrag, .heightDrag: subsystemTracked.formUnion(drags.bind(kind, op.payload))
            case .retireMotion:
                if let rawRuntime = op.payload["runtime"] as? String, let runtime = UInt64(rawRuntime),
                   let rawToken = op.payload["token"] as? String, let token = UInt64(rawToken) {
                    session?.transformInputHold?.retire(runtime: runtime, token: token)
                }
            case .create: register(newView(op))
            case .paragraph:
                applyParagraph(id, op.runs)
            case .props:
                if op.props["accessibilityElementsHidden"] != nil || op.clear.contains("accessibilityElementsHidden") { ariaVisibilityChanged = true }
                fragmentOffsetsWritten(op)
                if let view = views[id] { anchorChanges.noteProps(op, on: view) }
                views[id]?.applyProps(set: op.props, clear: op.clear)
                if op.props["value"] != nil { controls.valueWritten(id) }
                elements.propsChanged(id)
            case .flow:
                views[id]?.applyFlow(op.payload["shapes"] as? [[String: Any]] ?? [])
            case .style:
                guard let v = views[id] ?? leaving[id]?.view else { continue }
                let color = v.style["text_color"], old = v.style
                v.applyBatchStyle(op.style)
                if v.style["display"] != old["display"] || v.style["visibility"] != old["visibility"] { ariaVisibilityChanged = true }
                v.refreshPressInheritance()
                anchorChanges.note(id, from: old, to: v.style, popover: v.props["popover"] != nil)
                if views[id] === v { ownerTerms.styleChanged(id, from: old, to: v.style); titleBarRegions.styleChanged(id, from: old, to: v.style) }
                if v.surface != nil { v.applySurface() }
                // Paint motion re-sends a style per frame (LLP 1055.000 D6);
                // a view that paints in an appearance of its own says so
                // (LLP 1062 D4).
                if v.style["text_color"] != color { session?.noteAppearance(v) }
            case .children: chrome.place(id, op.ids); placeChildren(op, reparented: &reparented)
            case .surface:
                if let v = views[id] { subsystemTracked.insert(id); session?.canvases.surface(view: v, name: op.payload["name"] as? String ?? "", values: op.payload["values"] as? Data ?? Data("[]".utf8)) }
            case .canvas2d: if session?.drainingForQuit != true, let v = views[id] { subsystemTracked.insert(id); canvas2d.apply(id, op.payload, layer: v.layer) }
            case .svg:
                if let v = views[id] {
                    let hadCursor = v.hasSvgShapeCursor
                    v.hasSvgScene = true; subsystemTracked.insert(id)
                    svg?.scene(id, op.payload, layer: v.layer, dark: v.drawsDark, clock: session?.clock, limit: v.style["dynamic_range_limit"]?.string, tint: v.viewTint)
                    v.syncSvgFocusAfterScene()
                    if v.hasSvgShapeCursor != hadCursor { noteCursorRects(v) }
                    v.syncHoverTracking()
                }
            case .animations:
                subsystemTracked.insert(id)
                boxAnimations.animations(id, op.payload, layer: views[id]?.layer, clock: session?.clock)
                views[id]?.applyTransform()
            case .command:
                let name = op.payload["name"] as? String ?? ""
                if name == "preventDefault" { defaultPrevented = true; break }
                if name == "stopPropagation" { propagationStopped = true; break }
                onCommand?(name, op.payload["args"] as? [Any] ?? [], (op.payload["source"] as? NSNumber)?.uint32Value)
            case .exit: beginExit(id)
            case .flight: subsystemTracked.insert(id); flightHost.begin(op)
            case .land: flightHost.land(id)
            case .rank:
                if let rank = op.rank { views[id]?.setRank(rank); fixedOverlay.noteRank(id) }
            case .layoutHits, .layoutHitsWithdrawn: break
            case .sticky: subsystemTracked.insert(id); stickies.apply(id, op.payload)
            case .fragments: views[id]?.applyColumns(op.payload)
            case .table: subsystemTracked.insert(id); tableGrid.apply(id, op.payload)
            case .unknown: subsystemTracked.insert(id); blocks.applied(op); ownerTerms.applied(op)
            case .renew: renew(id)
            case .destroy: destroyOne(id, retired: &retired)
            case .roots:
                chrome.place(roots: op.ids)
                let children = op.ids.compactMap { views[$0] }
                dialogs.children(root, children)
                menus.children(root, children)
                let mounted = children.filter { !dialogs.owns($0) && !menus.owns($0) && !flightHost.isFlying($0) }
                placeChildren(children, mounted: mounted, in: root, reparented: &reparented)
            case .frame:
                guard let v = views[id] else { continue }
                applyFrame(v, NSRect(x: op.x, y: op.y, width: op.w, height: op.h))
            case .fieldContent:
                views[id]?.applyFieldContent(op)
            case .content:
                if let v = views[id] {
                    v.content = CGSize(width: op.w, height: op.h)
                    v.contentOrigin = CGPoint(x: op.x, y: op.y)
                    if isApplying { scrollFitOwed.insert(id) } else { v.fitScroll() }
                }
            case .present:
                guard let v = views[id] ?? leaving[id]?.view else { continue }
                let x = CGFloat(op.x)
                switch op.property {
                case "translate": v.translatePx = CGPoint(x: x, y: CGFloat(op.y)); v.translatePercent = CGPoint(x: CGFloat(op.w), y: CGFloat(op.h)); v.applyTransform()
                case "layout": v.layoutOffset = CGPoint(x: x, y: CGFloat(op.y)); v.layoutResize = CGSize(width: CGFloat(op.w), height: CGFloat(op.h)); v.applyTransform(); v.applySurface()
                case "scale": v.scale = CGPoint(x: x, y: CGFloat(op.y)); v.applyTransform()
                case "rotate": v.rotate = x; v.rotationAxis = [op.y, op.w, op.h]; v.applyTransform()
                case "opacity": v.presentedAlpha = x; v.alphaValue = v.disabledShown ? x * NodeView.disabledOpacity : x; v.refreshPressOpacity()
                case "flight": flightHost.present(id, x)
                default: break
                }
            default: break
            }
        }
        if languageChanged { invalidateHyphenatedParagraphsForLanguage() }
        // Ids a later op made again keep their index entries.
        if !retired.isEmpty { let gone = retired.filter { views[$0] == nil }; chrome.forget(all: gone); dragIndex.forget(all: gone); inputGates.forget(all: gone); ownerTerms.forget(all: gone); titleBarRegions.forget(all: gone) }
        fixedOverlay.sync(in: self); regridMoved(); if !renewing.isEmpty { renewsApplied() }
        NodeView.inkPlaced(reparented.compactMap { views[$0] })
        if !flightHost.isEmpty { flightHost.batchApplied() }
        tables.sync(batch)
        dataTables.sync(batch)
        syncDragDestinations()
        navigation.sync(batch, reparented: reparented)
        sidebar.sync(batch)
        if !pendingTips.isEmpty { settleTips() }
        // The page's canvas colour is the first root's background — what
        // shows beyond a document shorter than the viewport, as a browser
        // paints the root element's background over the whole canvas.
        // Unset, the platform's window background (LLP 1115 D2).
        paintCanvas(canvasColor())
        insetScrollersFromChrome()
        ownerTerms.writeScrollers(geometryChanged: structureChanged || batch.ops.contains { $0.op == .frame || $0.op == .present })
        if !keepFit || !viewport.hasCurrentDocumentFit {
            if !batch.ops.isEmpty || batch.rootTabs != nil || batch.routeInspectors != nil || batch.controls || batch.layoutProvisional {
                textViewportIndex = nil
            }
            // Not to a layout the window no longer shows: the window's owner holds its extent (`ExactView.fit`)
            if session?.view?.transitionHeld != true { fitDocument() }
        } else if batch.ops.contains(where: { $0.property != "opacity" && selection.mayMoveParagraph($0.id) }) {
            textViewportIndex = nil
        }
        let first = root.subviews.first as? NodeView
        let fit = first?.props["viewportFit"]
        if fit != viewportFit { viewportFit = fit; onViewportFit?() }
        session?.canvases.cancelMovedControls()
        PaintOrder.flush()
        session?.canvases.captureIfNeeded()
        // What the batch's `scrollIntoView`s will move, and the scrollers it writes `scrollTop` to (LLP 1070.000 §15).
        let names = Set(session?.pendingElementScrolls ?? [])
        let authored = (names.isEmpty ? [] : views.values.filter { $0.props["id"].map(names.contains) == true })
            + scrollers.union(pendingScrolls).compactMap { views[$0] }.filter { $0.pendingScrollTop != nil || $0.pendingScrollLeft != nil }
        noteSnapTypeChanges(snapKinds)
        for id in scrollers.union(pendingScrolls) {
            guard let node = views[id] else { continue }
            if !collections.owns(node.id) { node.restoreScrollPosition(authored: authored.contains { $0.isDescendant(of: node) }) }
            if node.pendingScrollTop != nil || node.pendingScrollLeft != nil { collections.userIntent(node.id) }
            node.settleZoom() // the zoom, then the batch's offsets in its extent (LLP 1057.001.000 D2)
            node.applyPendingScroll()
            ScrollEnd.whileScrolling { node.resnap() }
        }
        pendingScrolls.removeAll()
        segments.sync()
        controls.sync()
        dialogs.sync()
        attachRegionPopovers()
        menus.sync()
        if glassGroups.reconcile() { fitDocument() }
        positionContexts()
        if bar || toolbar.inputsChanged() {
            toolbar.sync()
            menus.repointWindowed()
        } else {
            #if DEBUG
            toolbar.shadowCheck()
            #endif
        }
        shortcuts.sync()
        presentTips()
        statusItems.sync()
        if hasNodeAddOrRemove || ariaVisibilityChanged || !reparented.isEmpty || hasChildrenOp { selection.structureChanged() }
        else if structureChanged { selection.renewsChanged(orderChanged: styleOpPresent) }
        // The key-view loop is read only by a key event (Tab): it is marked
        // stale here and rebuilt when one arrives (`flushKeyViewLoop`), not
        // walked over every mounted node on every batch of a scroll.
        if structureChanged || batch.ops.contains(where: { $0.op == .props }) {
            keyViewLoopStale = true
        }
        // The nodes this batch touched and the views above them, as iOS
        // passes them: a full pass sorted every view in the session on
        // every batch, a list's scroll included.
        var changedIDs = Array(batch.ops.lazy.filter { Self.accessibilityOps.contains($0.op) }.map(\.id))
        if let reads = batch.controlReads { changedIDs.append(contentsOf: reads.keys) }
        let changed = touchedAndAbove(changedIDs).union(reparented)
        for id in touchedAndAbove(pressChanged) { views[id]?.endPressCrossFade() }
        let ariaProps = batch.ops.filter { $0.op == .props && ($0.props["accessibilityDisabled"] != nil || $0.clear.contains("accessibilityDisabled")) }.map(\.id)
        let disabledRoots = Set(ariaProps).union(reparented.filter { id in
            guard let node = views[id] else { return false }
            return node.isAccessibilityEnabled() != (!node.disabled && !node.ariaUnavailable)
        })
        let visibilityChanged = !reparented.isEmpty || ariaVisibilityChanged || (batch.controls && batch.controlReads == nil)
        syncAccessibility(changed: changed, disabledRoots: disabledRoots, visibilityChanged: visibilityChanged)
        _ = chrome.takeChangedNames()
        if !batch.ops.isEmpty { restScheduler.noteActivity(presenter: self) }
    }

    /// A node's view, as its `create` op makes it; `register` puts it in the table.
    func newView(_ op: BatchOp) -> NodeView {
        let v = NodeView(id: op.id, kind: op.kind, presenter: self)
        v.handlers = op.handlers
        v.applyStyle(v.presented(op.style))
        v.applyProps(set: op.props, clear: [])
        v.embedFrame(self)
        return v
    }
    private func register(_ v: NodeView) {
        views[v.id] = v
        dragIndex.note(v)
        titleBarRegions.note(v)
        elements.created(v)
        if v.kind == "text" { textWorkOwed.insert(v.id) }
        if v.kind == "list" { listViews[v.id] = v }
        if v.kind == "video" { leaves?.created(v) }
    }

    /// A `children` op.
    func placeChildren(_ op: BatchOp, reparented: inout Set<UInt32>) {
        let id = op.id
        guard let parent = views[id] else { return }
        let want = fixedOverlay.place(parent, ScrollportBars.place(parent, regionPopoverChildren(op.ids, of: parent), in: self), in: self).compactMap { views[$0] } // D12's bars aside
        let container = parent.container
        dialogs.children(container, want)
        menus.children(container, want)
        tables.children(id, want)
        dataTables.children(id, want)
        let mounted = want.filter { !dialogs.owns($0) && !menus.owns($0) && !blocks.owns($0) && !tables.owns($0, in: id) && ($0.superview as? DataTableCell)?.home !== parent && !flightHost.isFlying($0) }
        placeChildren(want, mounted: mounted, in: container, under: parent, reparented: &reparented)
    }

    private static let accessibilityOps: Set<BatchOp.Kind> = [.create, .props, .style, .children, .paragraph, .flow, .frame, .fieldContent]

    /// The views a batch touched and every view above them, as the batch
    /// left the hierarchy: what a pass reading a subtree must revisit.
    private func touchedAndAbove<S: Sequence>(_ ids: S) -> Set<UInt32> where S.Element == UInt32 {
        var seen = Set<UInt32>()
        for id in ids {
            var view: NSView? = views[id]
            while let current = view {
                if let node = current as? NodeView, !seen.insert(node.id).inserted { break }
                view = (current as? DataTableCell)?.home ?? current.superview
            }
        }
        return seen
    }

    /// Align an enclosing context panel's preview with its source, while
    /// keeping the panel inside the visible viewport.
    /// A scroll whose batch skipped the pass (`ExactSession.applyUnlessEmpty`):
    /// a context preview follows its source out of the scrolled box.
    func scrolledWithoutPass() { positionContexts() }

    func positionContexts() {
        for preview in carrying("contextTarget") {
            guard let target = preview.props["contextTarget"],
                  let source = views.values.first(where: { $0.props["id"] == target }),
                  source.window != nil else { continue }
            var ancestor = preview.superview as? NodeView
            while let node = ancestor, node.layoutPosition != "absolute" {
                ancestor = node.superview as? NodeView
            }
            guard let panel = ancestor, let parent = panel.superview else { continue }
            let sourceBox = source.convert(source.bounds, to: parent)
            let port = viewport.convert(viewport.bounds, to: parent)
            // Static wrappers do not contain the panel. Clamp against its
            // nearest positioned ancestor, expressed in the parent coordinates.
            var containing = parent
            while containing !== root && containing.superview !== root {
                if let node = containing as? NodeView, node.layoutPosition != "static" { break }
                guard let ancestor = containing.superview else { break }
                containing = ancestor
            }
            let region = containing.convert(containing.bounds, to: parent)
            let minimum = max(region.minY, port.minY + 8)
            let maximum = min(region.maxY, port.maxY - 8) - panel.bounds.height
            let top = max(minimum, min(sourceBox.minY - preview.convert(preview.bounds, to: panel).minY, maximum))
            if panel.frame.origin.y != top { panel.setFrameOrigin(CGPoint(x: panel.frame.minX, y: top)) }
        }
    }

    /// The key-view loop (KeyViewLoopMac.swift): whether a batch changed
    /// what it is built from, the Keyboard Navigation setting it was built
    /// for, and for each view that can hold the focus and is no stop, the
    /// stop before it (where Shift-Tab goes).
    package var keyViewLoopStale = false
    var keyViewLoopMode: Bool?
    let keyViewBefore = NSMapTable<NSView, NSView>.weakToWeakObjects()
    /// HTML's sequential focus navigation starting point: a fragment target
    /// or a control that lost focus by becoming disabled (`tabFromStart`).
    weak var tabStart: NSView?

    /// An op touched a node (LLP 1014 D4 a): every canvas it is painted
    /// through captures again at the end of the batch — the canvas above
    /// it, and itself for its own `children` op.
    func touched(_ id: UInt32, children: Bool = false, textChanged: Bool = false, paintsText: Bool = true) {
        // A filtered box draws again when it or anything in it changes.
        guard let start = views[id] ?? leaving[id]?.view else { return }
        if let boxFilters, !boxFilters.isEmpty { boxFilters.touched(start) }
        if paintsText {
            var paragraph: NodeView? = start
            while let node = paragraph, node.kind == "text" {
                if textChanged || children { node.invalidateText() }
                node.needsDisplay = true
                paragraph = node.superview as? NodeView
            }
        }
        if children, start.overlay != nil { start.needsCapture = true }
        if let c = start.paragraphOwner.canvasAbove { c.needsCapture = true }
    }
}


extension NSRect {
    /// The rect inside the given edges (never negative in size).
    func insetBy(left: CGFloat, top: CGFloat, right: CGFloat, bottom: CGFloat) -> NSRect {
        NSRect(x: minX + left, y: minY + top, width: max(0, width - left - right), height: max(0, height - top - bottom))
    }
}
/// The display link's Objective-C target: `Presenter` is not an `NSObject`.
final class PumpTarget: NSObject {
    var fire: ((TimeInterval) -> Void)?
    @objc func tick(_ link: CADisplayLink) { fire?(link.targetTimestamp - link.timestamp) }
}
#endif
