// The view that presents a session on AppKit (LLP 1031 D1, D3): an
// ordinary NSView the containing app places with Auto Layout or frames.
// Its bounds are the session's viewport; a bounds change is the existing
// resize path; the safe-area insets (the titlebar under
// `viewport-fit=cover`) are its own container's, sent through the existing
// `env(safe-area-inset-*)` path. Bounded containment: the session's page
// scrolls inside this view exactly as the standalone host's does.
#if os(macOS)
import AppKit
import AVFoundation

extension ExactSession {
    /// The page's canvas colour as the view draws it: the first root's
    /// background, or the window background when it has none. It is clear
    /// when the root's background is translucent: the view then draws no
    /// canvas, and the containing app's views show behind the page (LLP
    /// 1031 D3). A full-size-content window paints it behind its titlebar.
    public var pageBackground: NSColor { presenter.pageBackground }
}

public final class ExactView: NSView {
    public let session: ExactSession
    public override func selectAll(_ sender: Any?) { session.presenter.selection.selectAll(in: window) }
    /// The first root's `copy` with nothing focused (`RootEdits`), else the text selection's.
    @objc public func copy(_ sender: Any?) { if !rootEdits.perform(#selector(NodeView.copy(_:))) { session.presenter.selection.copy() } }
    /// Edit ▸ Cut, Copy and Paste with nothing focused, after the window in its responder chain.
    private lazy var rootEdits: RootEdits = { let edits = RootEdits(); edits.presenter = session.presenter; return edits }()
    /// Edit ▸ Speech over the selected text, as a browser speaks a page's
    /// selection; a field's `NSTextView` answers first while it has
    /// the focus. Spoken Content's voice and rate, as AppKit's own.
    @objc public func startSpeaking(_ sender: Any?) {
        let text = session.presenter.selection.selectedText()
        guard !text.isEmpty else { return }
        let utterance = AVSpeechUtterance(string: text)
        utterance.prefersAssistiveTechnologySettings = true
        Self.speech.stopSpeaking(at: .immediate)
        Self.speech.speak(utterance)
    }
    @objc public func stopSpeaking(_ sender: Any?) { Self.speech.stopSpeaking(at: .immediate) }
    private static let speech = AVSpeechSynthesizer()
    private weak var hud: NSVisualEffectView?
    private var lastScreen: CGSize?
    private var fitPending = false
    private var lastDisplayScale: CGFloat = 0
    private var shortcutMonitor: Any?
    private var windowToolbarObservation: NSKeyValueObservation?
    private var toolbarVisibilityObservation: NSKeyValueObservation?
    private var windowTitleVisibilityObservation: NSKeyValueObservation?
    private var geometryObservers: [NSObjectProtocol] = []
    private var insetsPending = false
    /// The display mode every preferences word carries, `fullscreen` exactly when it is that mode (LLP 1039
    /// D7): the window's as the runtime took it from `fit`, or, before a boot, as the boot is to take it.
    package private(set) var published: UInt32 = 0
    /// Between the window owner's `holdFullScreenTransition` calls the extent waits, and so does a
    /// replacement (`ReplacementQueue`).
    private(set) var transitionHeld = false
    /// Recorded direction of an active full-screen transition (`true` entering, `false` exiting, `nil`
    /// none/unspecified): AppKit can leave `.fullScreen` clear inside `windowWillEnterFullScreen`, so
    /// `ExactWindowCommands` checks this before `styleMask`.
    private(set) var fullScreenTransitionEntering: Bool? = nil
    /// Advances at each full-screen transition edge so a held selected-plan reload knows whether a
    /// transition crossed its wait (`Replacement.swift`).
    private(set) var fullScreenTransitionEpoch: UInt64 = 0
    /// Depth of synchronous view reparentings (`holdWindowReport`): suppresses transient window reports
    /// without holding `ReplacementQueue`.
    private var windowReportHoldDepth = 0
    private var windowReportHeld: Bool { transitionHeld || windowReportHoldDepth > 0 }
    /// The window's `.fullScreen`, read at mount and when a transition ends: the mask can be set from
    /// `willEnterFullScreen`, so an overlay change alone keeps this reading (LLP 1039 D7).
    private var windowFullscreen = false
    /// The window's display mode: `fullscreen` in its full screen, `window-controls-overlay` under the owner's overlay, else `standalone`.
    private var reading: UInt32 { windowFullscreen ? 2 : controlsOverlay ? 4 : 0 }
    /// The runtime has yet to take the window's display mode, which goes with the next extent it takes.
    var modePending: Bool { reading != published }

    /// The window's delegate holds from `windowWillEnter/ExitFullScreen` to `windowDidEnter/Exit…` or
    /// `windowDidFailTo…`, so the extent reaches the runtime with the display mode and `fullscreen`.
    /// Only a delegate hears a failure: a window whose delegate does not call this holds nothing.
    package func holdFullScreenTransition(_ held: Bool, entering: Bool? = nil) {
        if held != transitionHeld { fullScreenTransitionEpoch &+= 1 }
        transitionHeld = held
        fullScreenTransitionEntering = held ? entering : nil
        guard !held else { return }
        if windowReportHoldDepth == 0 {
            readingChanged(sampleWindow: true)
            // Batches applied while held left the document to this commit (`Presenter.apply`); there may be none
            if !session.presenter.applying, !session.presenter.viewport.hasCurrentDocumentFit { session.presenter.fitDocument() }
        }
        session.app.replacements.changed()
    }

    /// Hold window mode, extent and inset reports across a synchronous view reparenting (such as
    /// `DocumentWindow.compose()`), then sample the window once after reattachment. A permanent detach
    /// still samples `window == nil` on exit and reports `fullscreen = false`.
    package func holdWindowReport<T>(_ body: () throws -> T) rethrows -> T {
        windowReportHoldDepth += 1
        defer {
            windowReportHoldDepth -= 1
            assert(windowReportHoldDepth >= 0, "unbalanced holdWindowReport")
            if windowReportHoldDepth == 0, !transitionHeld {
                readingChanged(sampleWindow: true)
                if !session.booted, window != nil { fit() }
                session.tellPreferences()
                session.tellPage()
            }
        }
        return try body()
    }

    /// The window's reading may have changed (at mount, `didEnter`/`didExitFullScreen`, the overlay, a
    /// transition's end): `fit` tells it, or the boot to come takes it. All but the overlay read `.fullScreen` again.
    private func readingChanged(sampleWindow: Bool = false) {
        if windowReportHeld { return }
        if sampleWindow { windowFullscreen = window?.styleMask.contains(.fullScreen) == true }
        guard session.booted else { published = reading; return }
        fit()
    }

    private func scheduleInsets() {
        guard !insetsPending else { return }
        insetsPending = true
        // AppKit finishes updating safe areas after its frame/toolbar notification.
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.insetsPending = false
            guard self.session.state != .destroyed else { return }
            self.syncInsets()
        }
    }

    private func observeEnvironment() {
        geometryObservers.forEach(NotificationCenter.default.removeObserver)
        geometryObservers = []
        var ancestor: NSView? = self
        while let view = ancestor {
            view.postsFrameChangedNotifications = true
            view.postsBoundsChangedNotifications = true
            for name in [NSView.frameDidChangeNotification, NSView.boundsDidChangeNotification] {
                geometryObservers.append(NotificationCenter.default.addObserver(forName: name, object: view, queue: .main) { [weak self] _ in
                    self?.session.presenter.titleBarRegions.sync()
                    self?.scheduleInsets()
                })
            }
            ancestor = view.superview
        }
        scheduleInsets()
    }

    public override func viewDidMoveToSuperview() {
        super.viewDidMoveToSuperview()
        observeEnvironment()
    }
    /// Screen changes and HDR suppression: HDR pictures re-plan (LLP 1100 D9).
    private var rangeObservers: [NSObjectProtocol] = []
    /// The adapter's hook for the first root's `viewport-fit` (window chrome
    /// is the window's business, LLP 1008 §9); the insets themselves are
    /// computed here.
    public var onViewportFit: (() -> Void)?
    /// The window's owner asks that its new window put the caret in the
    /// session's first key view (LLP 1115.000 D7.5), as AppKit does a
    /// window's `initialFirstResponder`: with Keyboard Navigation off the
    /// first text field, with none nothing. Done once, the turn after the
    /// first frame, unless the author's `autofocus` said where the focus
    /// goes or the first key view is in a canvas that takes input
    /// (`Presenter.focusInitialKeyView`). Off by default: a view embedded in
    /// someone else's window takes no focus they did not give it.
    public var focusesFirstKeyView = false

    /// The window owner opts in; embedded Exact views never claim chrome by
    /// mounting. Returns false rather than replacing an existing toolbar.
    @discardableResult public func attachWindowToolbar(to window: NSWindow) -> Bool {
        guard self.window === window else { return false }
        session.presenter.toolbar.onChange = { [weak self] in
            self?.onViewportFit?()
            self?.syncInsets()
        }
        return session.presenter.toolbar.attach(to: window)
    }
    public func detachWindowToolbar() { session.presenter.toolbar.detach() }

    /// Whether the session's root tab bar should be this view's window's
    /// sidebar now (LLP 1115.002 D3): the app has root tabs whose placement
    /// the author left unsaid, and this is not the agent's own chrome. The
    /// window's owner composes it (`ExactSidebarController`), as it opts in
    /// to the toolbar; a view mounted in someone else's window claims none.
    public var wantsWindowSidebar: Bool { session.presenter.sidebar.wanted }
    /// Whether a stack of the session shows its list beside its detail (LLP
    /// 1115.002 D4): the window's owner composes the same controller for it,
    /// with or without a sidebar, and a view in someone else's window keeps
    /// a stack that pushes.
    public var wantsWindowSplit: Bool { session.presenter.navigation.stackSplit.wanted }
    /// The owner hears when `wantsWindowSidebar` or `wantsWindowSplit`
    /// changes, after the batch that changed it.
    public var onWindowSidebar: (() -> Void)? {
        get { session.presenter.sidebar.onWanted }
        set { session.presenter.sidebar.onWanted = newValue; session.presenter.navigation.stackSplit.onWanted = newValue }
    }
    /// The view that spans the window's columns while the window's owner composes this view
    /// beside a sidebar or a detail's pane. Viewport units, media queries and the width the
    /// app reads are the window's there, not the page's column (LLP 1115.002 D8.2 item 7).
    /// The owner's layout says when its width has changed (`fit`).
    public weak var windowSpan: NSView?
    /// The window's owner put `window-controls-overlay`'s toolbar in the
    /// title bar (LLP 1039 D8): the title-bar area is beside the traffic
    /// lights in its band, and the display mode is that overlay.
    public var controlsOverlay = false {
        didSet { if controlsOverlay != oldValue { readingChanged() } }
    }
    public var hasWindowToolbar: Bool {
        guard let toolbar = session.presenter.toolbar.toolbar else { return false }
        return window?.toolbar === toolbar
    }

    public init(session: ExactSession) {
        // Under the agent its light is the app's before this view reads an
        // appearance, which a windowless view keeps: the control text is
        // primed from it before the first layout (LLP 1104 D4).
        #if EXACT_AGENT
        _ = Agent.systemAppearance
        #endif
        self.session = session
        super.init(frame: .zero)
        let viewport = session.presenter.viewport
        viewport.frame = bounds
        viewport.autoresizingMask = [.width, .height]
        addSubview(viewport)
        let fixed = session.presenter.fixedOverlay.viewportHolder
        fixed.frame = bounds
        fixed.autoresizingMask = [.width, .height]
        addSubview(fixed)
        session.view = self
        viewport.visibleSizeChanged = { [weak self] in self?.fit() }
        session.presenter.onViewportFit = { [weak self] in
            self?.onViewportFit?()
            self?.scheduleInsets()
        }
        var names: [Notification.Name] = [NSWindow.didChangeScreenNotification, NSApplication.didChangeScreenParametersNotification,
                                          NSWindow.didEnterFullScreenNotification, NSWindow.didExitFullScreenNotification]
        if #available(macOS 26, *) {
            names += [.NSApplicationShouldBeginSuppressingHighDynamicRangeContent,
                      .NSApplicationShouldEndSuppressingHighDynamicRangeContent]
        }
        rangeObservers = names.map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                MainActor.assumeIsolated {
                    guard let self, note.object == nil || note.object as AnyObject? === self.window || note.object is NSApplication else { return }
                    let fullScreen = note.name == NSWindow.didEnterFullScreenNotification || note.name == NSWindow.didExitFullScreenNotification
                    if fullScreen { self.readingChanged(sampleWindow: true) } else { self.session.tellPreferences() }
                    self.session.rasters?.displayChanged()
                    // The title bar leaves the window in full screen and comes back after it; a booted
                    // view already delivered insets and chrome in `readingChanged` -> `fit()`.
                    if fullScreen, !self.session.booted { self.syncInsets() }
                }
            }
        }
    }

    /// Whether this session's shortcuts and `key` handlers hear the window's
    /// keys: its view holds the focus, or nothing does — the window itself is
    /// the first responder — as a page's shortcuts hear keys with no element
    /// focused (jukebox F11). Of several sessions in one window, the first in
    /// view order hears them then.
    func ownsShortcutFocus(in other: NSWindow? = nil) -> Bool {
        // A sheet's window, or a popover's, holds this session's nodes alone (SheetsMac.swift).
        if let other, other !== window { return self.session.presenter.hosts(other) }
        let first = window?.firstResponder
        let responder = first as? NSView
        let editorOwner = (responder as? NSTextView)?.delegate as? NSView
        if responder?.isDescendant(of: self) == true || editorOwner?.isDescendant(of: self) == true { return true }
        // In the pane that holds this session's detail beside its list (LLP 1115.002 D4).
        let split = self.session.presenter.navigation.stackSplit
        if split.holdsFocus(responder) || split.holdsFocus(editorOwner) { return true }
        // This session's search field, which the window's toolbar hosts (LLP 1115.002 D2).
        if let node = self.session.presenter.keyTarget(first), node.pageField != nil { return true }
        guard let window, first == nil || first === window, let content = window.contentView else { return false }
        func session(in view: NSView) -> ExactView? {
            if let found = view as? ExactView { return found }
            for sub in view.subviews { if let found = session(in: sub) { return found } }
            return nil
        }
        return session(in: content) === self
    }

    /// The trackpad's swipe back from a pushed route, or forward to where
    /// Back left (LLP 1115.000 D5.1, D5.5, `BackSwipe`): the page's scroll
    /// view passes a sideways gesture up here when it is pinned for it and
    /// this says a swipe may be tracked. Under the agent none is
    /// (`BackSwipe.scroll`), so a scroller pulled at its edge keeps the pull.
    public override func wantsScrollEventsForSwipeTracking(on axis: NSEvent.GestureAxis) -> Bool {
        !ExactEnv.agentMode && axis == .horizontal
            && (session.presenter.navigation.canGoBack || session.presenter.navigation.canGoForward)
    }
    /// Whether a pull of `delta` on `axis` would begin a swipe `BackSwipe` tracks: sideways, toward a side
    /// history can go (a positive delta is Back's, `BackSwipe.way`). AppKit's question above has no direction.
    func tracksSwipe(on axis: NSEvent.GestureAxis, delta: CGFloat) -> Bool {
        guard !ExactEnv.agentMode, NSEvent.isSwipeTrackingFromScrollEventsEnabled, axis == .horizontal else { return false }
        return delta > 0 ? session.presenter.navigation.canGoBack : session.presenter.navigation.canGoForward
    }
    public override func scrollWheel(with event: NSEvent) {
        if !session.presenter.backSwipe.scroll(event) { super.scrollWheel(with: event) }
    }
    public override func swipe(with event: NSEvent) {
        if !session.presenter.backSwipe.swiped(deltaX: event.deltaX) { super.swipe(with: event) }
    }

    public override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if ownsShortcutFocus(), session.presenter.shortcuts.perform(event) { return true }
        if session.presenter.menus.key(event) || session.presenter.dialogs.key(event) { return true }
        return super.performKeyEquivalent(with: event)
    }

    deinit {
        if let shortcutMonitor { NSEvent.removeMonitor(shortcutMonitor) }
        rangeObservers.forEach(NotificationCenter.default.removeObserver)
        geometryObservers.forEach(NotificationCenter.default.removeObserver)
        session.presenter.menus.reset()
        session.presenter.dialogs.reset()
        session.presenter.toolbar.detach()
        session.presenter.titleBarRegions.reset()
    }

    required init?(coder: NSCoder) { nil }

    /// The first root's `viewport-fit` prop (`"cover"` or nothing).
    public var viewportFit: String? { session.presenter.viewportFit }
    /// What the window's root route says of full-size content (LLP 1123 D16), `nil` where it says nothing.
    public var fullSizeContent: Bool? { session.presenter.rootFullSizeContent }
    /// Whether content underlaps the window's title bar and toolbar (`fullSizeContent`, `viewport-fit=cover`, or `controlsOverlay`).
    public var underlapsChrome: Bool { fullSizeContent ?? (viewportFit == "cover" || controlsOverlay) }

    public override func layout() {
        super.layout()
        fit()
    }

    /// A frame change from autoresizing does not run `layout()`; this does.
    public override func resizeSubviews(withOldSize oldSize: NSSize) {
        super.resizeSubviews(withOldSize: oldSize)
        fit()
    }

    /// Boot at the first real size (an embedder's view), else resize; the
    /// insets go in the same commit and chrome follows. Owed while a restart
    /// holds the runtime, the last-told size untouched: ResetGate replays it
    /// after the batch. Owed too while a full-screen transition or reparenting holds reports.
    package func fit() {
        if windowReportHeld || session.runtime.holds("resize(width:height:)") { return }
        if Owner.shared.isServingMain {
            if !fitPending {
                fitPending = true
                DispatchQueue.main.async { [weak self] in
                    guard let self else { return }
                    self.fitPending = false
                    guard self.session.state != .destroyed else { return }
                    self.fit()
                }
            }
            return
        }
        if session.presenter.deferGeometry({ [weak self] in self?.fit() }) { return }
        session.presenter.dialogs.layout()
        session.presenter.menus.layout()
        let size = session.presenter.viewportSize
        // A collapsed view keeps the extent the runtime has: its window's reading and insets go alone
        guard size.width > 0, size.height > 0 else {
            if tell(Runtime.ViewChange()) != .refused { syncChrome() }
            return
        }
        let scale = session.devicePixelScale
        session.rasters?.fit(size: size, scale: scale)
        if scale != lastDisplayScale {
            lastDisplayScale = scale
            if let surfaces = SurfacesLink.installed { session.apply(surfaces.display(session.runtime, scale: scale)) }
            session.rasters?.displayChanged()
            session.controlTextChanged() // text line boxes round to the page's device pixels (LLP 1008 §3)
            session.tellDisplayScale() // a hairline is one device pixel of the page (LLP 1115.000 D10.3)
            session.presenter.regridAll() // every box on the new device pixels (`PixelGridMac.swift`)
        }
        if !session.booted {
            // A refused boot is terminal (LLP 1031 D8): the session says why
            // in `bootError`, and a layout does not ask again.
            if case .failed = session.state { return }
            // Prime the resolved window span before boot so viewport units and
            // `exactViewport()` see `windowSpan` on the first batch.
            let bootScreen = resolvedScreen(for: size)
            let primed = session.primeView(Runtime.ViewChange(screen: .some(bootScreen)),
                                           fold: session.presenter.fold, displayScale: Double(scale))
            // An embedder's view boots the session at its first real size;
            // the standalone adapter booted it before the window showed.
            session.boot(size: size)
            guard session.booted else { return }
            if primed { lastScreen = bootScreen }
        }
        var change = Runtime.ViewChange()
        let screen = resolvedScreen(for: size)
        if screen != lastScreen {
            change.screen = .some(screen)
        }
        let resized = size != session.committedViewportSize
        if resized {
            change.size = size
        }
        let outcome = tell(change, screen: screen)
        if outcome == .accepted, resized { session.natives.scopesChanged() }
        if outcome != .refused { syncChrome() }
    }

    /// Route `ExactSession.resize(_:)` through the view's combined size, window span, safe-area inset
    /// and display-mode report so a pending or refused full-screen transition preserves all of them.
    package func resize(to size: CGSize) {
        if windowReportHeld || session.runtime.holds("resize(width:height:)") { return }
        var change = Runtime.ViewChange()
        var screen: CGSize?
        if size.width > 0, size.height > 0 {
            let nextScreen = resolvedScreen(for: size)
            screen = nextScreen
            if nextScreen != lastScreen { change.screen = .some(nextScreen) }
        }
        let resized = size != session.committedViewportSize
        if resized || !(size.width > 0 && size.height > 0) {
            change.size = size
        }
        let outcome = tell(change, screen: screen)
        if outcome == .accepted, resized { session.natives.scopesChanged() }
        if outcome != .refused { syncChrome() }
    }

    private var cssZoom: CGFloat { session.presenter.viewport.magnification }

    private func resolvedScreen(for size: CGSize) -> CGSize {
        // The span's width counts once it is laid out in this view's window.
        let span = windowSpan.flatMap { $0.window != nil && $0.window === window && $0.bounds.width > 0 ? $0.bounds.width / cssZoom : nil }
        return CGSize(width: span ?? size.width, height: size.height)
    }

    private func safeInsets() -> NSEdgeInsets {
        // In CSS px: the view's points over the page zoom, as a browser's `env()` lengths are.
        let zoom = cssZoom
        let safe = (viewportFit == "cover" || fullSizeContent == true) ? safeAreaInsets : NSEdgeInsetsZero
        return NSEdgeInsets(top: safe.top / zoom, left: safe.left / zoom, bottom: safe.bottom / zoom, right: safe.right / zoom)
    }

    private static func insetsEqual(_ a: NSEdgeInsets, _ b: NSEdgeInsets) -> Bool {
        a.top == b.top && a.left == b.left && a.bottom == b.bottom && a.right == b.right
    }

    private enum TellOutcome { case unchanged, accepted, refused }

    /// `change`, with changed safe-area insets, layout regions and the window's mode when owed: the
    /// runtime commits extent, insets and mode in one, keeps what it has, or refuses them together
    /// (LLP 1039 D7, D9). Cached presenter/view state advances only when the runtime takes the call.
    @discardableResult
    private func tell(_ change: Runtime.ViewChange, screen: CGSize? = nil) -> TellOutcome {
        guard session.booted else { return .unchanged }
        var change = change
        let nextInsets = safeInsets()
        if !Self.insetsEqual(nextInsets, session.presenter.insets) {
            change.insets = (nextInsets.top, nextInsets.right, nextInsets.bottom, nextInsets.left)
        }
        let zoom = cssZoom
        let nextRegions = LayoutRegionsMac.insets(of: self).map { $0 / zoom }
        if !regionsTold || nextRegions != session.presenter.regions {
            change.regions = .some(nextRegions)
        }
        let next = reading
        let owed = next != published
        if owed {
            let held = published
            published = next // what the word is made from, until the runtime takes it
            change.windowMode = session.preferenceBits()
            published = held
        }
        guard !change.isEmpty else { return .unchanged }
        var outcome = TellOutcome.refused
        session.view(change) { taken in
            outcome = taken ? .accepted : .refused
            guard taken else { return }
            if let screen, change.screen != nil { self.lastScreen = screen }
            if change.insets != nil { self.session.presenter.insets = nextInsets }
            if change.regions != nil { self.regionsTold = true; self.session.presenter.regions = nextRegions }
            if owed { self.published = next }
        }
        return outcome
    }

    public override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        session.controlTextChanged()
        fit()
        session.presenter.svg?.rescale(clock: session.clock)
    }

    /// The page zoom moved (ZoomMac.swift): the viewport is another size in
    /// CSS px, its device pixels another scale, and its insets other lengths.
    func zoomChanged() {
        fit()
        if !session.booted { syncInsets() }
        session.presenter.svg?.rescale(clock: session.clock)
    }

    public override func viewWillMove(toWindow newWindow: NSWindow?) {
        if newWindow !== window { session.natives.windowLeaving(window); rootEdits.leave(window); session.presenter.titleBarRegions.windowLeaving(window) }   // its window hatch ends while the window is there
        if newWindow !== window { session.presenter.releaseEarlyPress(nil) } // its monitor goes, which would release it (LLP 1005)
        super.viewWillMove(toWindow: newWindow)
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window is RoutePanel {
            if hud == nil {
                let effect = NSVisualEffectView(frame: bounds)
                effect.material = .hudWindow
                effect.blendingMode = .behindWindow
                effect.state = .active
                effect.autoresizingMask = [.width, .height]
                addSubview(effect, positioned: .below, relativeTo: session.presenter.viewport)
                hud = effect
                session.presenter.navigation.resync()
            }
        } else {
            if let hud { hud.removeFromSuperview(); session.presenter.navigation.resync() }
        }
        session.presenter.paintCanvas(session.presenter.canvasColor())
        ExactApp.shared.refreshDevPills() // in the window it joined, or another's (DevPill.swift)
        observeEnvironment()
        toolbarVisibilityObservation = nil
        windowTitleVisibilityObservation = window?.observe(\.titleVisibility, options: [.new]) { [weak self] _, _ in self?.scheduleInsets() }
        windowToolbarObservation = window?.observe(\.toolbar, options: [.initial, .new]) { [weak self] window, _ in
            guard let self else { return }
            self.toolbarVisibilityObservation = window.toolbar?.observe(\.isVisible, options: [.new]) { [weak self] _, _ in self?.scheduleInsets() }
            self.scheduleInsets()
        }
        session.natives.scopesChanged()
        if window == nil { session.presenter.menus.reset(); session.presenter.dialogs.reset(); FileDrag.left(session.presenter) }
        if !windowReportHeld {
            session.tellPreferences()
            readingChanged(sampleWindow: true)
        }
        if windowReportHoldDepth == 0 {
            session.tellPage() // `hasFocus` is this window's
        }
        session.rasters?.setPaused(window == nil)
        session.canvases.refreshLifecycle()
        if session.presenter.toolbar.window !== window { session.presenter.toolbar.detach() }
        else { session.presenter.toolbar.sync() }
        if let shortcutMonitor { NSEvent.removeMonitor(shortcutMonitor); self.shortcutMonitor = nil }
        if let window { rootEdits.join(window) }
        if window != nil {
            // Text editors can consume control chords before the responder chain.
            // Route declared commands first, scoped to this session's focused view.
            shortcutMonitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged, .leftMouseDown, .leftMouseUp, .leftMouseDragged, .rightMouseDown, .rightMouseUp, .rightMouseDragged, .otherMouseDown, .otherMouseUp, .otherMouseDragged, .mouseMoved, .scrollWheel, .magnify]) { [weak self] event in
                guard let self else { return event }
                #if EXACT_INSPECT
                // Inspect mode's monitor has every event (InspectMac.swift): none is the app's.
                if Inspect.on || InspectHost.draining { return event }
                #endif
                // A `focusout` a blur still owes, in any session (another's monitor may take the event
                // first), goes before anything hears this event (`FocusEvents.deliverOwed`), and so does
                // one a `focusout` handler's own blur owes; a few rounds, should a handler always blur.
                var rounds = 0
                while FocusEvents.owing > 0, rounds < 3 {
                    rounds += 1
                    for session in ExactApp.shared.sessions { session.presenter.focusEvents.deliverOwed() }
                }
                switch event.type {
                case .otherMouseDown, .mouseMoved, .scrollWheel, .magnify: return event
                default: break
                }
                // An early press in an editor no tracking took is released at its up, wherever it goes;
                // its up while its down still bubbles waits for the down (LLP 1005).
                if event.type == .leftMouseUp, self.session.presenter.releaseEarlyPress(event) { return nil }
                // A non-editor click that blurred a Markdown field flushes after
                // AppKit delivers `mouseUp` so a button under the pointer stays put.
                if event.type == .leftMouseUp, !self.session.presenter.mouseChain.earlyBubbling,
                   self.session.presenter.mouseChain.tracked == nil,
                   self.session.presenter.mouseChain.deferredBlurs.count > 0 {
                    let presenter = self.session.presenter, win = event.window
                    DispatchQueue.main.async { [weak presenter, weak win] in
                        guard let presenter, !presenter.hasActivePress(in: win) else { return }
                        presenter.flushDeferredBlurs(in: win)
                    }
                }
                // AppKit routes drags and ups to no view once the pressed view (or an ancestor of it)
                // leaves its window or hides (`display: none`); forward matching-button events here.
                if self.session.presenter.mouseChain.early == nil, self.session.presenter.mouseChain.tracked == nil,
                   let source = self.session.presenter.pointerSource,
                   source.window == nil || source.isHiddenOrHasHiddenAncestor {
                    if [.leftMouseDragged, .rightMouseDragged, .otherMouseDragged].contains(event.type),
                       self.session.presenter.mouseChain.matchesHeldDrag(event) {
                        source.pointerDragged(event)
                    } else if [.leftMouseUp, .rightMouseUp, .otherMouseUp].contains(event.type),
                              self.session.presenter.mouseChain.matchesHeldUp(event) {
                        source.pointerReleased(event)
                    }
                }
                guard self.session.presenter.hosts(event.window) else { return event }
                // The reader's press in a list, before any handler here can make a request in answer.
                self.session.presenter.collections.heard(event)
                // A window may hold several sessions: the one under the pointer steps its history.
                if event.type == .otherMouseUp, event.window === self.window,
                   self.bounds.contains(self.convert(event.locationInWindow, from: nil)) { self.session.presenter.historyButton(event) }
                // A modifier pressed is a keydown on the web (`"Shift"`), and
                // released a keyup; to AppKit a flags change, which
                // goes on to it either way.
                if event.type == .flagsChanged {
                    if self.ownsShortcutFocus(in: event.window) { _ = self.session.presenter.keyDown(event); self.session.presenter.keyUp(event) }
                    return event
                }
                if event.type != .keyDown && event.type != .keyUp {
                    // A click is a new place for Tab to start from (`tabStart`): the window's, as before.
                    if event.type == .leftMouseDown || event.type == .rightMouseDown {
                        // A press outside a field composing text commits it before the press runs, as Chrome's mousedown does.
                        self.session.presenter.commitCompositionBefore(event)
                        self.session.presenter.tabStart = nil
                        // A press on a held node, or in it, lets its hold go (HeldState.swift), whatever view takes it.
                        self.session.presenter.heldPointerDown(event)
                    }
                    self.session.presenter.tables.pointer(event)
                    self.session.presenter.menus.pointer(event)
                    // A click on the window behind a `closedby="any"` sheet is the sheet's.
                    if self.session.presenter.dialogs.pointer(event) { return nil }
                    if event.type == .leftMouseDown, let window = event.window,
                       let frame = window.contentView?.superview ?? window.contentView,
                       let hit = TableRowCell.whatIsThere({ frame.hitTest(frame.superview?.convert(event.locationInWindow, from: nil) ?? event.locationInWindow) }),
                       hit.isDescendant(of: self), TitleBarAreaMac.press(event, on: hit, titleGround: false) { return nil }
                    // A press in an editor: its `pointerdown` before NSWindow focuses it (LLP 1005).
                    // Prevented there, the window does not get the down: the focus stays where it is.
                    if self.session.presenter.pressEditorFirst(event) { return nil }
                    return event
                }
                let presenter = self.session.presenter
                let deferredKeyViewLoop = presenter.prepareKeyViewLoop(for: event, in: event.window)
                let focused = self.ownsShortcutFocus(in: event.window)
                let code=KeyCodes.mac[Int(event.keyCode)] ?? "Unidentified"
                if focused, event.modifierFlags.intersection([.command,.control]).isEmpty,
                   self.session.canvases.pressedControlKey(code,down:event.type == .keyDown,timestamp:event.timestamp) {return nil}
                // Shortcuts, then the `key` handlers (before a field editor can
                // take the key), then the menus' and dialogs' defaults.
                guard !presenter.routeKey(event, focused: focused) else { return nil }
                presenter.finishKeyViewLoopPreparation(deferredKeyViewLoop, in: event.window)
                return presenter.dialogs.appKitEvent(event)
            }
        }
        // Mounted and visible participate in frame demand (D3): an unmounted
        // view wants no frames; a mounted one asks again.
        session.frames.run(window != nil && session.frames.hasWork)
        if window != nil { fit(); session.presenter.syncAccessibility() }
        // In a window's sidebar pane, or out of it: the sidebar stands for
        // the tablist only while it is in a window (SidebarMac.swift).
        session.presenter.sidebar.sync()
        session.presenter.titleBarRegions.sync()
    }

    /// The insets the kernel gets: under `viewport-fit=cover` the view's own
    /// safe area (the titlebar, when the window's content includes it);
    /// zero otherwise. Then AppKit's layout regions (LLP 1123 D10) and the
    /// title-bar area beside the window's controls. Held during a full-screen
    /// transition or reparenting so insets reach the runtime with the new mode.
    public func syncInsets() {
        if windowReportHeld || session.runtime.holds("insets(top:right:bottom:left:)") { return } // (owed, as `fit`: ResetGate)
        if session.presenter.deferGeometry({ [weak self] in self?.fit() }) { return }
        if session.booted {
            let size = session.presenter.viewportSize
            if modePending || (size.width > 0 && size.height > 0 && (size != session.committedViewportSize || resolvedScreen(for: size) != lastScreen)) {
                fit()
                return
            }
            if tell(Runtime.ViewChange()) == .refused { return }
        }
        syncChrome()
    }

    private func syncChrome() {
        session.presenter.insetScrollersFromChrome()
        session.presenter.ownerTerms.rewriteAll()
        session.presenter.toolbar.fitListSeparator()
        session.presenter.titleBarRegions.sync()
        guard session.booted else { return }
        session.presenter.blocks.publishSession()
        guard !windowReportHeld, !modePending else { return }
        let zoom = cssZoom
        let area = TitleBarAreaMac.rect(of: self, cover: underlapsChrome, overlay: controlsOverlay)?.map { $0 / zoom }
        if !titlebarTold || area != session.presenter.titlebarArea {
            if session.reportTitlebarArea(area) {
                titlebarTold = true
                session.presenter.titlebarArea = area
            }
        }
    }
    /// Whether the runner has the layout regions (LLP 1123 D10) and the title-bar area.
    private var regionsTold = false, titlebarTold = false

    /// After a restart from a new plan: the new runner knows nothing of the
    /// window offer and insets — hand them over again, and fit the root. AppKit has no fold
    /// (LLP 1078 D5): `continuous`, one segment, told once at every boot so
    /// the facts are never the bake's — or what an agent preferred.
    func rebooted() {
        lastScreen = nil
        let i = session.presenter.insets
        if i.top != 0 || i.left != 0 || i.bottom != 0 || i.right != 0 {
            if !session.reportInsets(top: i.top, right: i.right, bottom: i.bottom, left: i.left) {
                session.presenter.insets = NSEdgeInsetsZero
            }
        }
        regionsTold = false; titlebarTold = false  // the next fit tells the new runner
        session.segments(session.presenter.fold)
        viewDidChangeEffectiveAppearance()
        needsLayout = true
    }

    /// Paint motion resolves `light-dark()` by this view's appearance (LLP 1062).
    public override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        session.controlTextChanged()
        session.scheme(dark: effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua)
        // The window's bar resolved its inks, tints and painted faces by the old appearance, and a
        // `light-dark()` pair puts no op on the wire when the scheme turns.
        session.presenter.toolbar.sync()
        // The app's `setScheme` arrives here, as the system's does; iOS's, through `tellPreferences` (LLP 1122 D4).
        session.app.buildFactsMoved()
    }
}

extension ExactView: NSMenuItemValidation {
    /// Start Speaking with text selected, Stop Speaking while it speaks,
    /// Copy with text selected or a root that hears it (`RootEdits`).
    public func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(copy(_:)): rootEdits.hearer(#selector(NodeView.copy(_:))) != nil || !session.presenter.selection.selectedText().isEmpty
        case #selector(toggleFrameHealth(_:)): validateFrameHealthItem(item)
        case #selector(startSpeaking(_:)): !session.presenter.selection.selectedText().isEmpty
        case #selector(stopSpeaking(_:)): Self.speech.isSpeaking
        default: true
        }
    }
}
#endif
