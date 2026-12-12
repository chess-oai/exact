// ExactMac: the standalone macOS app as an adapter over ExactKit (LLP 1031
// D1) — a window, one session, one view, the default services, the dev
// menu. Host glue; the app is the static library (runner + kernel + data
// crate + baked plan).
//
// EXACT_SMOKE=1 prints the boot time and the startup phases after the first
// frames and exits — what `scripts/metrics.mjs` reads. EXACT_AGENT=1 is the
// agent API (LLP 1012, `Agent.swift`): the driver owns the clock and drives
// the app over stdio; `scripts/smoke.mjs` is a script of its operations.
// EXACT_AGENT=live (`--live`) is the same carrier on an ordinary launch: the
// wall clock and normal scheduling, input and reads but no clock.
import AppKit
import ExactKit
import ExactComposition
import ExactLaunchParts

// The session's clock starts with `main` (`ExactEnv.t0`).
let mainAt = Date().timeIntervalSince1970
_ = ExactEnv.t0
AgentLink.install()

ProcessRelaunch.waitIfRequested()
// The app's preloads leave before AppKit starts (LLP 1162.000 D4).
ExactLaunch.beginPreloads()
ExactEnv.stamp("preloads")

// The process's own start (exec), from the kernel: what happened before
// `main` — dyld, the Swift runtime, the static library's initializers.
func processStart() -> Double? {
    var info = kinfo_proc()
    var size = MemoryLayout<kinfo_proc>.stride
    var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
    guard sysctl(&mib, 4, &info, &size, nil, 0) == 0 else { return nil }
    let t = info.kp_proc.p_starttime
    return Double(t.tv_sec) + Double(t.tv_usec) / 1e6
}
let execToMainMs = processStart().map { (mainAt - $0) * 1000 }

let smoke = ExactEnv.smoke
let agentMode = ExactEnv.agentMode
setvbuf(stdout, nil, _IOLBF, 0)
if ExactEnv.agentCarried { AgentLink.prepareStdio() }
let requestedRTL = ExactEnv.appMetadata["ExactLayoutDirection"] as? String == "rtl"
var directionArguments = UserDefaults.standard.volatileDomain(forName: UserDefaults.argumentDomain)
let directionLaunchOverride = directionArguments["AppleTextDirection"] != nil || directionArguments["NSForceRightToLeftWritingDirection"] != nil
// AppKit reads these Xcode pseudolanguage switches once, before its first
// window. Registered defaults do not reach it; the argument domain does
// (LLP 1060.000 §2). Preserve a launch argument naming either switch.
if requestedRTL && !directionLaunchOverride {
    directionArguments["AppleTextDirection"] = true
    directionArguments["NSForceRightToLeftWritingDirection"] = true
    UserDefaults.standard.setVolatileDomain(directionArguments, forName: UserDefaults.argumentDomain)
}
// Even without restorable windows, AppKit saves the application's own state some fifteen
// seconds after launch, and to do that it asks the window server for the order
// of its windows and waits for the reply on the main thread: 20 to 34 ms while
// a scroll keeps the server busy, a dropped frame. Encoding nothing in an
// `NSApplication` subclass only moves the wait to the next private caller of
// the same question, and the switch that ends it, the `ApplePersistence`
// default, is undocumented, which shipped code does not read (LLP 1035.003 §3).
let app = NSApplication.shared
ExactEnv.stamp("NSApplication.shared")
func directionName(_ direction: NSUserInterfaceLayoutDirection) -> String { direction == .rightToLeft ? "rtl" : "ltr" }
func checkLayoutDirection(_ window: NSWindow) {
    guard requestedRTL else { return }
    let application = app.userInterfaceLayoutDirection, titlebar = window.windowTitlebarLayoutDirection
    guard application != .rightToLeft || titlebar != .rightToLeft else { return }
    #if DEBUG
    fputs("exact: ERROR host.macos.layoutDirection=rtl did not mirror the whole window: NSApplication=\(directionName(application)), windowTitlebar=\(directionName(titlebar)), launch override=\(directionLaunchOverride)\n", stderr)
    #endif
}
// The manifest's fixed `userInterfaceStyle`, before any window or view reads an appearance.
app.appearance = ExactEnv.fixedAppearance
// Under a script (LLP 1012) the app is an accessory — no Dock tile, no
// activation, so a running smoke never takes the focus from whoever is
// typing; its window is made key for a `type` when one comes (`AgentMac`).
// A menu-bar app (`LSUIElement`) stays one: no Dock tile (LLP 1133.025 D4).
app.setActivationPolicy(ExactEnv.agentCarried || LaunchKind.accessory ? .accessory : .regular)
ExactEnv.stamp("setActivationPolicy")
// EXACT_AGENT_ACTIVATE=1 (set only by scripts/measure-controls.mjs, never by
// default): this one run is activated and its window made key, as AppKit
// draws a control's accent only in a key window; the app in front before it
// is put back when it quits (LLP 1121 stage 9 F2).
let agentActivates = ExactEnv.agentActivates
let keepsFrontmostApp = ExactEnv.agentCarried && !agentActivates
let frontBefore = agentActivates ? NSWorkspace.shared.frontmostApplication : nil
/// The app in front before an activated agent run, in front again: at every
/// exit (the agent's own `exit` at the end of its input, AppKit's quit, an
/// interrupt), never launching or reopening one that has gone.
func frontAgain() {
    guard let front = frontBefore, !front.isTerminated, front.processIdentifier != ProcessInfo.processInfo.processIdentifier else { return }
    // (Cooperative activation: this app, still in front, yields to it.)
    if #available(macOS 14.0, *) { NSApp.yieldActivation(to: front) }
    if !front.activate() { fputs("exact: could not put \(front.bundleIdentifier ?? "the app that was in front") back in front\n", stderr) }
}
nonisolated(unsafe) var interrupted: DispatchSourceSignal?
if agentActivates {
    atexit { frontAgain() }
    // An interrupt (a terminal's ctrl-c reaches the whole group) quits through exit too, on the main queue (not in
    // the signal handler, where AppKit's restore is not safe).
    signal(SIGINT, SIG_IGN)
    interrupted = DispatchSource.makeSignalSource(signal: SIGINT, queue: .main)
    interrupted?.setEventHandler { exit(130) }
    interrupted?.resume()
}
let appReadyMs = ExactEnv.wall()

/// The one session and its view; the session's clock is the agent's under a script.
let exact = ExactComposition.app
ExactEnv.stamp("composition")
final class Adapter: ExactSessionDelegate {
    /// The capabilities: `setScheme` is the app's appearance — `light`,
    /// `dark`, or `system`, as the web's `color-scheme`, where following the
    /// user's preference is the absence of an override rather than a third
    /// appearance (the manifest's fixed `userInterfaceStyle`, when it has
    /// one); `openURL` is a link the reader followed (`TextSelectionMac`);
    /// anything else is named and refused.
    func exactSession(_ session: ExactSession, command name: String, args: [Any]) {
        guard session.acceptsRouting, windows.contains(where: { $0.session === session }) else { return }
        switch name {
        case "setScheme":
            switch args.first as? String {
            case "dark": app.appearance = NSAppearance(named: .darkAqua)
            case "light": app.appearance = NSAppearance(named: .aqua)
            default: app.appearance = ExactEnv.fixedAppearance
            }
        case "openURL": open(args.first as? String ?? "", from: session, answer: session.openURLAnswer(args))
        // `window.close()` (studio diary R17): the window this session
        // shows, without asking its `beforeunload` again.
        case "close": windows.first { $0.session === session }?.close()
        // The window's own commands (LLP 1069.010): its full screen, opacity,
        // frame and level, `ExactWindowCommands`.
        case "requestFullscreen", "exitFullscreen", "setWindowOpacity", "setBounds", "setWindowAlwaysOnTop", "setWindowIgnoreMouseEvents", "setAspectRatio":
            guard let window = windows.first(where: { $0.session === session })?.window else { return session.log("\(name) refused: no session window") }
            if agentMode { session.log(([name] + args.map { String(describing: $0) }).joined(separator: " ")) }
            _ = ExactWindowCommands.perform(name, args, on: window, log: session.log)
        // Bare `focus()`, as the web's `window.focus()` (LLP 1133.025 §8): the
        // session's window shown if hidden, brought forward, and the app asks
        // to be activated, which macOS 14's cooperative activation decides.
        case "focus":
            if agentMode { session.log("focus window") }
            windows.first { $0.session === session }?.front()
        // `hideWindow()` (LLP 1133.025 D4): what the person's close does to a
        // window the app keeps, the app still running; refused where it ends.
        case "hideWindow":
            guard let window = windows.first(where: { $0.session === session }) else { return }
            if agentMode { session.log("hideWindow") }
            ExactWindowCommands.hide(window.window, keeps: window.keepsWindow, log: session.log)
        case "relaunch":
            guard !delegate.relaunching, delegate.quitting?.holding != true else { return }
            delegate.relaunching = true
            ProcessRelaunch.requestQuit(holding: { delegate.quitting?.holding == true }) { app.terminate(nil) }
        default: FileHandle.standardError.write(Data("exact: unknown command \(name)\n".utf8))
        }
    }

    /// A followed link. One that names a local file or directory is a
    /// document for this app (a Markdown link to the file beside it); one
    /// that names a page goes to whatever handles pages, and one of a scheme
    /// the app declares (`open_url.schemes`, OpenURL.swift) to what Launch
    /// Services registered for it. Nothing else opens: a link comes out of a
    /// document this app did not write, and handing an arbitrary scheme to
    /// Launch Services is handing it whatever is registered for that scheme
    /// (LLP 0382 — fail closed, loudly). `answer` hears whether it opened,
    /// or, where the agent's drive only journals the open, whether an app
    /// is registered for it.
    private func open(_ target: String, from session: ExactSession, answer: @escaping (Bool) -> Void) {
        let registered = { (url: URL) in NSWorkspace.shared.urlForApplication(toOpen: url) != nil }
        guard !target.isEmpty else { return answer(false) }
        // A link beside a document the person chose (LLP 1069.010 D1).
        if target.hasPrefix("doc:/") { ExactDocuments.deliver([target], to: session); return answer(true) }
        // The app's settings (LLP 1133.002 D11): macOS has no page per app, so
        // Privacy & Security's Location Services, the one permission a module
        // asks for today. Under the agent, journaled only.
        if target == "app-settings:" {
            let pane = "x-apple.systempreferences:com.apple.preference.security?Privacy_LocationServices"
            session.log("openURL app-settings: opens \(pane)\(agentMode ? " (not under the agent)" : "")")
            guard let url = URL(string: pane) else { return answer(false) }
            return answer(agentMode ? registered(url) : NSWorkspace.shared.open(url))
        }
        let url = URL(string: target)
        let local = url?.isFileURL == true ? url!.standardizedFileURL.path
            : target.hasPrefix("/") ? URL(fileURLWithPath: target).standardizedFileURL.path : nil
        if let local, FileManager.default.fileExists(atPath: local) {
            ExactDocuments.deliver([local], to: session, keep: false)
            return answer(true)
        }
        if let url, session.openDeclaredScheme(url, open: { url, done in done(NSWorkspace.shared.open(url)) },
                                               registered: registered, answer: answer) { return }
        guard let url, ["http", "https", "mailto"].contains(url.scheme?.lowercased() ?? "") else {
            FileHandle.standardError.write(Data("exact: refused to open \(ExactEnv.refusedOpenName(target))\n".utf8))
            return answer(false)
        }
        answer(NSWorkspace.shared.open(url))
    }
}
let adapter = Adapter()
let launchURL = ExactEnv.environment["EXACT_LAUNCH_URL"].flatMap { URL(string: $0) }
var launchDevelopmentURL: URL?

/// Undeclared, a Mac document window's size (LLP 1115 wave 1), not a
/// phone's; a script keeps the phone-sized window its coordinates assume.
let scripted = agentMode || smoke
let (size, minimumSize, pageMinimumWidth) = ExactDocuments.windowSizes(scripted: scripted)

/// The manifest's `display_override` (LLP 1039 D8): the first mode a Mac
/// window takes decides, as a browser takes the first it supports.
/// `window-controls-overlay` gives an app without routes the platform's
/// tall title row over its page.
let windowControlsOverlay: Bool = {
    let taken: Set<String> = ["window-controls-overlay", "standalone", "minimal-ui", "browser"]
    return (ExactEnv.appMetadata["ExactDisplayOverride"] as? [String])?.first(where: taken.contains) == "window-controls-overlay"
}()

/// The process's physical footprint, what Activity Monitor calls its
/// memory: what a second session costs is read as the difference.
func footprint() -> UInt64 {
    var info = task_vm_info_data_t()
    var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
    let kr = withUnsafeMutablePointer(to: &info) {
        $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) }
    }
    return kr == KERN_SUCCESS ? info.phys_footprint : 0
}

/// One window: its own session and view (LLP 1031 D1). The first is the
/// app's; under `launch_handler`'s `navigate-new` every further document,
/// and every File ▸ New Window, gets one of these (LLP 1069.010 D4) — a ⌘N
/// window shows no document until one lands in it — and the windows share one
/// `tabbingIdentifier`, so AppKit's window tabs come with them.
final class DocumentWindow: NSObject, NSWindowDelegate, NSWindowRestoration {
    /// The agent's label: the window's name (`main`, or a link's `target`),
    /// or `window-<n>` for one that has none (LLP 1030.004 D3).
    let label: String
    /// Opened at a route by its name: the route alone (LLP 1030.004 D2).
    let rooted: Bool
    let session: ExactSession
    let view: ExactView
    let window: NSWindow
    /// The document delivered here last; `nil` while the window shows the
    /// app's own start, which the next document takes rather than opening
    /// a window beside it.
    var document: String? {
        // The proxy icon in the title bar (LLP 1069.010 D6): the document's
        // own file, for a path; a folder's shows the folder.
        didSet { window.representedURL = document.flatMap { $0.hasPrefix("/") ? URL(fileURLWithPath: $0) : nil } }
    }
    /// The app asked to close (`close()`): its `beforeunload` is not asked again.
    private(set) var closing = false
    /// When this window was asked for (ms on the process clock) and the
    /// process's footprint just before: a later session's time to first
    /// pixel and its memory are measured from these.
    let openedMs = ExactEnv.wall()
    let footprintBefore = footprint()
    private var stamped = false

    init(label: String, first: Bool, rooted: Bool = false, panel: Bool = false) {
        self.label = label
        self.rooted = rooted
        session = exact.makeSession(delegate: adapter, label: label)
        session.openWindow = { location, target, resume in openTarget(location, target, resume: resume) }
        session.openPanel = { [weak session] location, target in
            if let existing = windows.first(where: { $0.label == target && !$0.closing }), !(existing.window is RoutePanel) {
                session?.log("panel refused: window \(target) is already open as an ordinary window")
                return
            }
            openTarget(location, target, panel: true)
        }
        // Each document's window is its session's own; the process is several
        // sessions', so none owns it (LLP 1075.003.000.001 §2.1.1).
        session.hatchesOwnWindow = true
        if ExactEnv.agentFreezes { session.clock = 0 }
        if first, let url = launchURL {
            if ExactDevelopmentLink.claims(url) { launchDevelopmentURL = url }
            else { session.openURL(url) }
        }
        view = ExactView(session: session)
        if first { ExactEnv.stamp("Presenter (NSScrollView)") }
        let rect = NSRect(origin: .zero, size: size)
        if panel {
            window = RoutePanel(contentRect: rect, behind: AgentLink.windowsBehind)
        } else {
            window = ExactDocumentWindow(contentRect: rect, styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
            if AgentLink.windowsBehind { window.level = .agentBehind; window.collectionBehavior.formUnion([.managed, .participatesInCycle]) }
        }
        super.init()
        // AppKit's own opening animation, and window tabs only where documents
        // have windows of their own (LLP 1115.000 D7.9).
        if !panel { ExactDocuments.furnish(window) }
        else if ExactEnv.agentMode { window.animationBehavior = .none }
        checkLayoutDirection(window)
        // Unused restoration makes AppKit wait on the window server during scrolls.
        window.isRestorable = false
        window.identifier = NSUserInterfaceItemIdentifier(first ? "Exact.MainWindow" : UUID().uuidString)
        window.restorationClass = DocumentWindow.self
        session.windowStateDidChange = { [weak self] in
            guard let self else { return }
            window.isRestorable = session.keepsWindowState
            window.invalidateRestorableState()
        }
        // An embedder's window is released by its owner; this one is held by
        // `windows` until it closes.
        window.isReleasedWhenClosed = false
        if first { ExactEnv.stamp("NSWindow") }
        // Until the app's `head` names it (LLP 1069.010 D6), the app's name.
        window.title = ExactEnv.appName
        if minimumSize.width > 0 || minimumSize.height > 0 {
            window.contentMinSize = minimumSize
            window.setContentSize(size)
        }
        // A new window puts the caret in its first key view (LLP 1115.000 D7.5),
        // unless the author's `autofocus` says where. The session does it the turn
        // after its first frame, when its launch autofocus runs, so no field editor
        // stands before the first pixel (`ExactView.focusesFirstKeyView`). Until
        // then nothing is focused, and a window whose first key view is in a canvas
        // that takes input stays so: AppKit's own pick as the window came on screen
        // gave such a canvas a caret in its first frame (found by the readback
        // fixture, LLP 1014).
        window.initialFirstResponder = view
        window.autorecalculatesKeyViewLoop = false
        view.focusesFirstKeyView = true
        window.delegate = self
        view.onViewportFit = { [weak self] in self?.coverChrome() }
        // Attaching the view can boot its embedded plan before this hook is installed.
        // Apply the current value even when the explicit boot keeps the same value.
        coverChrome()
    }

    /// `viewport-fit=cover` (LLP 1008 §9): the window's content includes the
    /// titlebar, the titlebar is transparent, and its height is the top safe-area
    /// inset — the same mapping a phone uses for the status bar. Anything else
    /// keeps a normal titled window and zero insets. The window is the adapter's;
    /// the insets are the view's (`ExactView.syncInsets`).
    func coverChrome() {
        // `window-controls-overlay` (LLP 1039 D8): while the session shows
        // no toolbar of its own (a route's header), an empty unified one
        // stands in the title bar, which the page underlaps, as a hand-built
        // window that draws its own title row does. Not in full screen,
        // where Chrome's overlay goes too; it comes back once the window is
        // windowed again, as the toolbar's height would otherwise change
        // under AppKit's exit animation.
        let overlay = !(window is RoutePanel) && windowControlsOverlay && toolbarAttached && !view.hasWindowToolbar
            && !enteringFullScreen && !window.styleMask.contains(.fullScreen)
        if overlay, window.toolbar == nil { window.toolbar = overlayToolbar }
        if !overlay, window.toolbar === overlayToolbar { window.toolbar = nil }
        view.controlsOverlay = overlay
        let cover = view.viewportFit == "cover" || overlay
        sidebar?.viewportFitChanged()
        // The window's root route says whether its content is full size (LLP 1123 D16), over the choice below
        let full = { (choice: Bool) in
            let wanted = self.view.fullSizeContent ?? choice
            if wanted != self.window.styleMask.contains(.fullSizeContentView) {
                if wanted { self.window.styleMask.insert(.fullSizeContentView) } else { self.window.styleMask.remove(.fullSizeContentView) }
            }
        }
        if cover {
            full(true)
            window.titlebarAppearsTransparent = !view.hasWindowToolbar
            window.titleVisibility = view.hasWindowToolbar ? .visible : .hidden
            // A translucent page draws no canvas: the window's own shows through it.
            let page = session.pageBackground
            if !(window is RoutePanel) { window.backgroundColor = page.alphaComponent > 0 ? page : .windowBackgroundColor }
            if #available(macOS 11.0, *) { window.titlebarSeparatorStyle = view.hasWindowToolbar ? .automatic : .none }
        } else {
            // A sidebar runs the window's full height, under the title bar
            // (LLP 1115.002 D3): the content is full size for it, and the
            // page starts under the bar in its own pane.
            full(sidebar != nil)
            window.titlebarAppearsTransparent = false
            window.titleVisibility = .visible
            if #available(macOS 11.0, *) { window.titlebarSeparatorStyle = .automatic }
        }
        // The bar a hand-built window has on this macOS, SwiftUI's own (LLP
        // 1115.002 D2): `.unified`, about 52 points on macOS 27, which is what
        // AppKit gives the style and not a number set here. A route's header
        // is this bar, so it has room for a title beside its items.
        if view.hasWindowToolbar || overlay { window.toolbarStyle = .unified }
        view.syncInsets()
    }
    /// The toolbar `window-controls-overlay` puts in the title bar: no
    /// items, so AppKit draws only its height (`coverChrome`).
    private lazy var overlayToolbar: NSToolbar = {
        let toolbar = NSToolbar(identifier: "exact.window-controls-overlay")
        toolbar.displayMode = .iconOnly
        toolbar.allowsUserCustomization = false
        return toolbar
    }()
    /// The session's own toolbar has had its chance at the window
    /// (`compose`), which takes none while the window has another.
    private var toolbarAttached = false
    private var enteringFullScreen = false
    // The view holds its extent through the transition, to tell it with the display mode it ends in
    func windowWillEnterFullScreen(_ notification: Notification) { view.holdFullScreenTransition(true, entering: true); enteringFullScreen = true; coverChrome() }
    func windowDidEnterFullScreen(_ notification: Notification) { enteringFullScreen = false; view.holdFullScreenTransition(false) }
    // Only the delegate hears AppKit fail (a locked session's window server makes no space), so it journals it.
    func windowDidFailToEnterFullScreen(_ window: NSWindow) {
        enteringFullScreen = false; coverChrome(); view.holdFullScreenTransition(false)
        session.log("full screen failed: AppKit could not take the window into its full-screen space")
    }
    func windowWillExitFullScreen(_ notification: Notification) { view.holdFullScreenTransition(true, entering: false) }
    func windowDidExitFullScreen(_ notification: Notification) { coverChrome(); view.holdFullScreenTransition(false) }
    func windowDidFailToExitFullScreen(_ window: NSWindow) {
        view.holdFullScreenTransition(false)
        session.log("full screen failed: AppKit could not take the window out of its full-screen space")
    }
    /// Off while the session's toolbar is attached, which takes the window
    /// only while it has no toolbar.
    private func attachToolbar() {
        if window.toolbar === overlayToolbar { window.toolbar = nil }
        view.attachWindowToolbar(to: window)
        toolbarAttached = true
    }

    /// The view goes into the window once its session has booted (the
    /// first window's boot is `finishLaunching`'s), then the window's
    /// chrome follows the app's.
    func attach() {
        view.onWindowSidebar = { [weak self] in self?.compose() }
        compose()
    }

    /// The window's content while the app's root tab bar is its sidebar.
    private var sidebar: (any WindowSplitting)?

    /// The window's content: the view; or, for an app whose root tab bar is
    /// the window's sidebar (LLP 1115.002 D3), a split view of that sidebar
    /// and the view. Composed when the view is attached and again when the
    /// app gains or loses such a tab bar. The window keeps its width and its
    /// top edge, and the area under its bars its height, as when a toolbar
    /// comes or goes. The page keeps the minimum width the window had, as
    /// its pane's: with the sidebar's own that is the narrowest the window
    /// goes. A script's window is the size asked for, so it has a minimum
    /// only where the script names one.
    private func compose() {
        // A sidebar for the root tab bar, a pane for a list's detail (LLP
        // 1115.002 D4), or both: one split view holds them.
        let rail = view.wantsWindowSidebar, wanted = rail || view.wantsWindowSplit
        if !wanted, sidebar == nil {
            // Neither, before or now: the view is the window's content.
            guard window.contentView !== view else { return }
            view.holdWindowReport {
                window.contentView = view
                attachToolbar()
                coverChrome()
            }
            return
        }
        // The same columns as before: nothing to compose.
        if let sidebar, wanted, sidebar.hasSidebar == rail { return }
        let was = window.frame, under = window.contentLayoutRect.height
        // Hold window reports across the temporary detach while installing or removing a sidebar
        // so a fullscreen window never emits a transient `fullscreen = false` commit.
        var installed = true
        view.holdWindowReport {
            if let old = sidebar {
                old.dismantle()
                sidebar = nil
                window.contentViewController = nil
            }
            if wanted {
                // Out of the window's content before the split view takes it.
                if window.contentView === view || window.contentView == nil { window.contentView = NSView() }
                // `pageMinimumWidth` bounds the unsplit page; `window.contentMinSize.width` bounds the window, and
                // `listMinimum`/`detailMinimum` bound a split's columns independently. The navigation family composes it.
                guard let split = NavigationLink.makeWindowSplit?(view, WindowSplitOptions(autosaveName: sidebarName, minimumPageWidth: pageMinimumWidth, sidebar: rail)) else {
                    window.contentView = view
                    coverChrome()
                    attachToolbar()
                    installed = false
                    return
                }
                sidebar = split
                // Full-size content, then the split view: the order AppKit
                // places a source list's first row by.
                split.install(in: window)
            } else {
                window.contentView = view
            }
            coverChrome()
            attachToolbar()
            coverChrome()
        }
        guard installed, !window.styleMask.contains(.fullScreen) else { return }
        let height = window.frame.height + under - window.contentLayoutRect.height
        window.setFrame(NSRect(x: was.minX, y: was.maxY - height, width: was.width, height: height), display: false)
    }

    /// Hand documents to this window's session.
    @discardableResult
    func deliver(_ paths: [String]) -> Bool {
        guard !paths.isEmpty, ExactDocuments.deliver(paths, to: session) else { return false }
        document = paths.last
        return true
    }

    /// In front — never activated under a script (LLP 1012), so a running
    /// smoke never takes the focus from whoever is typing, and shown behind
    /// the other apps' windows on the agent's clock (`AgentLink.windowsBehind`).
    /// Bare `focus()` (LLP 1133.005 D10): the app unhidden, the window
    /// deminiaturized and ordered front, and activation asked for, which
    /// macOS 14's cooperative activation may refuse; nothing more then.
    func front() {
        if AgentLink.windowsBehind { window.orderFront(nil); return } // in front of its own windows, in its level
        // A covered canvas stops rendering (LLP 1009 D4). Keep live frames visible while the person types elsewhere.
        if window is RoutePanel || keepsFrontmostApp { window.orderFrontRegardless(); return }
        if app.isHidden { app.unhide(nil) }
        if window.isMiniaturized { window.deminiaturize(nil) }
        window.makeKeyAndOrderFront(nil)
        if #available(macOS 14.0, *) { app.activate() } else { app.activate(ignoringOtherApps: true) }
    }

    /// The app's `close()`: the window goes, unasked.
    func close() {
        closing = true
        window.close()
    }

    /// What the agent's `state` says of this window (LLP 1069.010).
    var observed: [String: Any] {
        var row: [String: Any] = [
            "session": label, "name": name, "location": session.location ?? NSNull(), "rooted": rooted, "title": window.title, "document": document ?? NSNull(),
            "edited": window.isDocumentEdited, "representedURL": window.representedURL?.path ?? NSNull(),
            "key": window.isKeyWindow, "visible": window.isVisible, "tabs":window.tabbedWindows?.count ?? 1,
            "fullScreen": window.styleMask.contains(.fullScreen), "opacity": Double(window.alphaValue),
            "floating": AgentLink.windowsBehind ? window.requestedFloating : window.level == .floating,
            "clickThrough": window.ignoresMouseEvents, "footprintBefore": footprintBefore,
        ]
        row.merge(ExactWindowPlacement.observed(window)) { _, value in value }
        // The first window's is from the process's start (what `metrics`
        // reports); a later one's from when it was asked for.
        if let drawn = session.firstDrawMs { row["firstPixelMs"] = ((drawn - (label == "main" ? 0 : openedMs)) * 10).rounded() / 10 }
        return row
    }

    /// Whether a close puts this window away rather than closing it: it is
    /// `main`, and the app keeps running without it or its status item is
    /// placed (LLP 1133.025 D4, LLP 1030.004 D3).
    var keepsWindow: Bool { ExactDocuments.keepsWindow(main: label == "main", placesStatusItems: session.placesStatusItems) }

    /// The window's name, as the page's `name` reads it: empty for one
    /// opened without a name (LLP 1030.004 D2).
    var name: String { label.isUnnamedWindowLabel ? "" : label }

    /// The red button, File ▸ Close Window and ⌘W ask the app first
    /// (`beforeunload`, studio diary R17); a window it keeps stays. The
    /// `main` window of an app that keeps running is hidden instead (LLP
    /// 1069.010 D8).
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        if !closing, ExactDocuments.hidesOnClose(window, only: true, keepsRunning: keepsWindow) { return false }
        return closing || session.beforeUnload()
    }

    func windowDidBecomeKey(_ notification: Notification) {
        if !stamped, label == "main" { stamped = true; ExactEnv.stamp("windowDidBecomeKey") }
        agentReady()
    }
    /// Seen again, or no longer: the canvases follow (`Canvases.visible`).
    func windowDidChangeOcclusionState(_ notification: Notification) {
        session.occlusionChanged()
    }
    func window(_ window: NSWindow, willEncodeRestorableState coder: NSCoder) {
        coder.encode(session.windowState, forKey: "ExactWindowState")
        coder.encode(window is RoutePanel, forKey: "ExactWindowPanel")
        coder.encode(name, forKey: "ExactWindowName")
        coder.encode(session.location, forKey: "ExactWindowLocation")
    }

    static func restoreWindow(withIdentifier identifier: NSUserInterfaceItemIdentifier, state: NSCoder,
                              completionHandler: @escaping (NSWindow?, Error?) -> Void) {
        let archive = state.decodeObject(of: [NSDictionary.self, NSString.self], forKey: "ExactWindowState") as? [String: String] ?? [:]
        if firstWindow.window.identifier == identifier {
            firstWindow.session.restoreWindowState(archive)
            completionHandler(firstWindow.window, nil)
            return
        }
        let name = state.decodeObject(of: NSString.self, forKey: "ExactWindowName") as String?
        let location = state.decodeObject(of: NSString.self, forKey: "ExactWindowLocation") as String?
        let restored = openWindow(named: name?.isEmpty == false ? name : nil, at: location, panel: state.containsValue(forKey: "ExactWindowPanel") && state.decodeBool(forKey: "ExactWindowPanel"), restoring: (identifier, archive))
        completionHandler(restored.window, nil)
    }

    /// Bounded drain when a window closes while the app keeps running (5 s max).
    private var closeHold: QuitHold?

    func cancelCloseHold() {
        closeHold?.cancel()
        closeHold = nil
    }

    /// Closing a window takes its session out of command routing immediately
    /// while keeping it available to drain queued writes and join any app quit
    /// that starts before it finishes (LLP 1031 D2, LLP 1097 D10, LLP 1146 D2).
    func windowWillClose(_ notification: Notification) {
        // Keep `self` strongly retained in `closedForQuit` across AppKit's
        // notification so `NSWindow` is never deallocated inside it.
        windows.removeAll { $0 === self }
        if !closedForQuit.contains(where: { $0 === self }) { closedForQuit.append(self) }
        AgentLink.route(label, nil)
        if rooted, let location = session.location { lastLocation[label] = location }
        PageFacts.closed(window)
        session.beginQuitDrain()
        if DevMenu.session === session {
            if let next = windows.last { DevMenu.select(session: next.session) }
            else { DevMenu.session = nil }
        }
        // A window closed while a quit is decided/held, or the last window of
        // an app that quits with it: leave it in `closedForQuit` for
        // `applicationShouldTerminate` and `applicationWillTerminate`.
        if delegate.quitDecided || delegate.quitting?.holding == true
            || (windows.isEmpty && delegate.applicationShouldTerminateAfterLastWindowClosed(app)) {
            // AppKit counts ordinary windows when deciding whether to quit.
            if window is RoutePanel, windows.isEmpty, !delegate.quitDecided, delegate.quitting?.holding != true {
                DispatchQueue.main.async {
                    if windows.isEmpty, !delegate.quitDecided, delegate.quitting?.holding != true { app.terminate(nil) }
                }
            }
            return
        }
        // The app keeps running (another window stays open, or `navigate-new`):
        // drain queued writes within 5 s, then destroy the session unless a
        // quit took ownership meanwhile.
        let finishClose = { [self] in
            closeHold = nil
            guard !delegate.quitDecided, delegate.quitting?.holding != true else { return }
            closedForQuit.removeAll { $0 === self }
            session.destroy()
        }
        let hold = QuitHold(bound: 5, pending: { [self] in
            guard !delegate.quitDecided, delegate.quitting?.holding != true else { return false }
            return session.pumpQuitDrain()
        }, end: finishClose)
        if hold.hold() {
            closeHold = hold
        } else {
            DispatchQueue.main.async(execute: finishClose)
        }
    }
}

// EXACT_PLAN naming a local bake with its module (LLP 1116.003) is the launch
// generation: the first boot runs it fresh, as a build that baked it would.
let launchRefusal = ExactEnv.environment["EXACT_PLAN"].flatMap { path in
    ExactDevelopmentPlan(path).hasModule ? ExactDevelopmentPlan(path).installInitial(on: exact) : nil
}
let firstWindow = DocumentWindow(label: "main", first: true)
/// Every open window, oldest first.
var windows = [firstWindow]
/// Windows closed whose sessions wait for the quit (`windowWillClose`).
var closedForQuit: [DocumentWindow] = []
var windowCount = 1
/// Where each rooted window that closed last stood, by name: Settings…
/// reopens there (LLP 1030.004 D5).
var lastLocation: [String: String] = [:]
let session = firstWindow.session
let view = firstWindow.view
let window = firstWindow.window
window.center()
/// A drive's named display (`--display`), which the frame the person left the app at does not move it from.
let agentScreen = AgentDisplay.named
/// The frame the window was left at (its autosave). AppKit keeps the content
/// rect when `.fullSizeContentView` or a toolbar goes in, so a frame restored
/// only before the window's chrome lost the titlebar's height at every launch.
/// It is restored before boot, so the plan boots near its size, and
/// again once the window has its final style (`finishLaunching`), which is
/// when the name goes on: under it AppKit saves the frame each time it
/// changes, and the changes its chrome makes before then are not the
/// person's. Every app's is kept, declared size or not, as AppKit apps keep
/// theirs (LLP 1115 D8).
let frameName = scripted || agentScreen != nil ? nil : (ExactEnv.appMetadata["CFBundleIdentifier"] as? String).map { $0 + ".main" }
/// Where a sidebar's width, and whether the person hid it, are kept (LLP
/// 1115.002 D3): AppKit's autosave, as the frame's is, and not a script's.
let sidebarName = scripted ? nil : (ExactEnv.appMetadata["CFBundleIdentifier"] as? String).map { $0 + ".sidebar" }
if let frameName { window.setFrameUsingName(frameName) }
// Agent-driven apps run side by side (every session's smoke launches one):
// centred, each would cover the last and starve its Metal layer of drawables.
// Spread them by pid so no window is fully hidden.
let agentSpread: NSPoint = {
    guard agentMode else { return .zero }
    let k = CGFloat(Int(getpid()) % 6)
    return NSPoint(x: -120 + 48 * k, y: 60 - 24 * k)
}()
if agentScreen != nil { AgentDisplay.place(window, offset: agentSpread) }
else if agentMode { window.setFrameOrigin(NSPoint(x: window.frame.origin.x + agentSpread.x, y: window.frame.origin.y + agentSpread.y)) }
ExactEnv.stamp("center")

/// The window documents go to without a new one: the key window's, else
/// the newest.
func frontWindow(documentsOnly: Bool = false) -> DocumentWindow? {
    let candidates = documentsOnly ? windows.filter { !($0.window is RoutePanel) } : windows
    return candidates.first { $0.window.isKeyWindow } ?? candidates.first { $0.window.isMainWindow } ?? candidates.last
}

/// A window of its own (LLP 1069.010 D4): a new session, booted at the
/// window's size from the plan the first one runs, then shown beside the
/// window in front — or as a tab of it when its tab bar is showing. A
/// window opened by a link's `target` boots at the link's `location`
/// (LLP 1030.004): one with a name is rooted there, except `main`, which
/// is the whole app, and keeps its frame under that name; `_blank` and
/// File ▸ New Window have none.
@discardableResult
func openWindow(asTab: Bool = false, named: String? = nil, at location: String? = nil, panel: Bool = false,
                restoring: (NSUserInterfaceItemIdentifier, [String: String])? = nil) -> DocumentWindow {
    let beside = frontWindow()
    let label = named ?? { windowCount += 1; return "window-\(windowCount)" }()
    let w = DocumentWindow(label: label, first: false, rooted: named != nil && named != "main", panel: panel)
    if let (identifier, archive) = restoring {
        w.window.identifier = identifier
        w.session.restoreWindowState(archive)
    }
    w.session.launchWindow(name: w.name, at: location, rooted: w.rooted)
    if named == "settings" && !panel {
        // Apple's Settings window: no minimize, no zoom, never a tab (LLP 1030.004 D5).
        w.window.styleMask.remove(.miniaturizable)
        w.window.standardWindowButton(.zoomButton)?.isEnabled = false
        w.window.tabbingMode = .disallowed
    }
    let size = w.window.contentLayoutRect.size
    if let path = ExactEnv.environment["EXACT_PLAN"], !ExactDevelopmentPlan(path).hasModule,
       let bytes = FileManager.default.contents(atPath: path) {
        w.session.boot(plan: bytes, size: size)
    } else {
        w.session.boot(size: size)
    }
    w.attach()
    w.coverChrome()
    windows.append(w)
    if DevMenu.session == nil { DevMenu.select(session: w.session) }
    AgentLink.route(w.label, w.session)
    // A named window is where the person left it, as `main` is (not on a drive's named display).
    let frame = NSWindow.namedFrameAutosaveName(bundleID: ExactEnv.appMetadata["CFBundleIdentifier"] as? String,
                                                named: named, scripted: scripted, pinnedDisplay: agentScreen != nil)
    if restoring != nil {
        w.window.prepareNamedFrameAutosave(frame, restoring: true)
        return w // AppKit positions and orders restored windows.
    }
    if w.window.prepareNamedFrameAutosave(frame, restoring: false) {
        // Placed from the saved frame; autosave name is bound.
    } else if let beside {
        if !panel && !(beside.window is RoutePanel) && (asTab || beside.window.tabGroup?.isTabBarVisible == true) {
            beside.window.addTabbedWindow(w.window, ordered: .above)
        } else {
            w.window.setFrameTopLeftPoint(beside.window.cascadeTopLeft(from: NSPoint(x: beside.window.frame.minX, y: beside.window.frame.maxY)))
        }
    } else if agentScreen != nil {
        AgentDisplay.place(w.window)
    } else {
        w.window.center()
    }
    if let frame { w.window.setFrameAutosaveName(frame) }
    w.front()
    return w
}

/// A link to one of the app's paths whose `target` is `_blank` or a name
/// (LLP 1030.004 D1): `_blank` opens a window each time; the window of that
/// name comes forward, navigated to `location` when it shows another (a
/// rooted window's root replaced, after its `beforeunload`); none open, one
/// of that name opens there. `resume` (Settings…, D5) brings the window
/// forward as it stands, or opens it where it last stood.
func openTarget(_ location: String, _ target: String, resume: Bool = false, panel: Bool = false) {
    guard target != "_blank" else { openWindow(at: location); return }
    guard let open = windows.first(where: { $0.label == target && !$0.closing }) else {
        openWindow(named: target, at: resume ? lastLocation[target] ?? location : location, panel: panel)
        return
    }
    if !resume, !open.session.shows(location) {
        if !open.rooted { open.session.navigate(location, followed: true) }
        else if open.session.beforeUnload() { open.session.reroot(location) }
    }
    open.front()
}

/// Every route in ends here (LLP 1033 D3; the router `ExactDocuments.route`
/// names): the manifest's `launch_handler.client_mode` decides where each
/// document lands (LLP 1069.010 D4).
func route(_ paths: [String]) {
    guard !paths.isEmpty else { return }
    switch ExactDocuments.launchMode {
    case "navigate-new":
        for path in paths {
            // The window in front takes the document when it shows none yet;
            // otherwise the document has a window of its own.
            let target = frontWindow(documentsOnly: true).flatMap { $0.document == nil ? $0 : nil } ?? openWindow()
            if target.deliver([path]) { target.front() }
        }
    case "focus-existing":
        let front = frontWindow(documentsOnly: true) ?? openWindow()
        if front.document == nil { front.deliver(paths) }
        front.front()
    default:
        let front = frontWindow(documentsOnly: true) ?? openWindow()
        if front.deliver(paths) { front.front() }
    }
}
ExactDocuments.route = { route($0) }
// A document chosen in the app's own picker is the window's, as a routed
// one is: its proxy icon, and the next document goes to a window of its own.
ExactDocuments.shown = { session, url in
    windows.first { $0.session === session }?.document = url.standardizedFileURL.path
}
AgentLink.hostState = {
    ["layoutDirection": [
        "requested": requestedRTL ? "rtl" : "auto", "launchOverride": directionLaunchOverride,
        "application": directionName(app.userInterfaceLayoutDirection),
        "windows": windows.map { ["session": $0.label, "titlebar": directionName($0.window.windowTitlebarLayoutDirection)] },
        "mirrored": app.userInterfaceLayoutDirection == .rightToLeft && !windows.isEmpty
            && windows.allSatisfy { $0.window.windowTitlebarLayoutDirection == .rightToLeft },
    ] as [String: Any], "documents": [
        "launchMode": ExactDocuments.launchMode,
        "windows": windows.map(\.observed),
        "recent": ExactDocuments.recent,
        "openRecentMenu": DevMenu.openRecentTitles,
        "footprint": footprint(),
    ] as [String: Any], "menus": DevMenu.menuBar]
}

final class Delegate: NSObject, NSApplicationDelegate {
    /// AppKit decodes the window's property-list archive with secure coding.
    func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool { true }
    func applicationWillFinishLaunching(_ notification: Notification) {
        LaunchKind.install()
        ExactComposition.installNotificationClicks(on: exact, boot: nil, activate: { session in windows.first { $0.session === session }?.front() })
        ExactComposition.installWakes(on: exact)
        ExactComposition.installReach(on: exact)
    }
    /// The Dock menu, one menu: the manifest's shortcuts, then the app's (LLP
    /// 1133.023 D3), then the front window's session's `-exact-menu="dock"`
    /// buttons (LLP 1133.025 D5), above AppKit's own items.
    func applicationDockMenu(_ sender: NSApplication) -> NSMenu? {
        let shortcuts = ExactShortcuts.dockMenu(), buttons = frontWindow()?.session.dockMenu
        guard let shortcuts, let buttons else { return shortcuts ?? buttons }
        shortcuts.autoenablesItems = false // a disabled button's item stays dimmed
        shortcuts.addItem(.separator())
        for item in buttons.items { buttons.removeItem(item); shortcuts.addItem(item) }
        return shortcuts
    }
    /// A Spotlight result of the app's index opened (LLP 1133.023 D4), or a
    /// universal link (LLP 1038 D8): before boot, the launch location.
    func application(_ application: NSApplication, continue userActivity: NSUserActivity, restorationHandler: @escaping ([any NSUserActivityRestoring]) -> Void) -> Bool {
        if userActivity.activityType == NSUserActivityTypeBrowsingWeb, let url = userActivity.webpageURL {
            let target = frontWindow() ?? openWindow()
            if target.session.openURL(url) { target.front() }
            return true
        }
        guard let location = ExactComposition.location(of: userActivity) else { return false }
        (frontWindow() ?? openWindow()).front()
        exact.open(location: location)
        return true
    }
    override init() {
        ExactEnv.stamp("delegate init")
        ExactLaunch.shared.delegateInit()
        ExactLaunch.shared.runLaunchParts(ExactLaunchParts.all)
        super.init()
    }
    /// A one-window app quits with its window; one whose documents each
    /// get a window (`navigate-new`, LLP 1069.010 D4) stays, as a Mac
    /// document app does, for File ▸ New Window, Open and the Dock (LLP 1115 D8).
    /// AppKit asks this when its last window is ordered out, so it is asked
    /// too when an app that keeps running hides its window (LLP 1069.010 D8), and that
    /// app ends only after its own `close()`.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        // A window a status item reaches, or that a launch with no window
        // made, is hidden, not gone (LLP 1133.025 D4, D6).
        if windows.contains(where: { $0.window is RoutePanel && $0.window.isVisible && !$0.closing }) { return false }
        if windows.contains(where: { !$0.closing && ($0.session.placesStatusItems || PageFacts.isUnshown($0.window)) }) { return false }
        return ExactDocuments.endsWithoutWindows(hiding: windows.contains { !$0.closing })
    }
    /// The Dock icon clicked, or the app opened again, with no window
    /// showing: the window an app that keeps running hid comes back as it
    /// was (LLP 1069.010 D8); a `navigate-new` app opens a new one.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        // Hidden by `keepRunning`, by a close while a status item is placed,
        // or by a launch with no window (LLP 1133.025 D4, D6).
        // `main` first, as it was; closed (an app that does not keep
        // running, another window still open), booted again at the start
        // location (LLP 1030.004 D3).
        if !flag, ExactDocuments.launchMode != "navigate-new" {
            let away = { (w: DocumentWindow) in !w.window.isVisible && !w.window.isMiniaturized }
            if let main = windows.first(where: { $0.label == "main" && !$0.closing }) {
                if away(main) { main.front(); return false }
            } else if !windows.isEmpty {
                openWindow(named: "main")
                return false
            }
            if let hidden = windows.first(where: away) { hidden.front(); return false }
        }
        guard !flag, windows.isEmpty, ExactDocuments.launchMode == "navigate-new" else { return true }
        openWindow()
        return false
    }
    /// ⌘Q asks each window's app first (`beforeunload`, studio diary R17):
    /// the first that keeps itself open comes forward with whatever it asks
    /// and the quit stops there; once answered, its `close()` closes it, and
    /// the last window closing ends the app. Nothing is held while the app
    /// asks (LLP 1069.010 D7). Once the quit is decided, each native module
    /// starts its quit work (`ExactModule.willQuit`), and the quit is held
    /// while that work runs, storage an answer started is still landing or
    /// a request with effects is in flight: one hold, five seconds at most
    /// for all of it (LLP 1097 D10, LLP 1146 D2, LLP 1069.010 Q4). AppKit's
    /// modal loop keeps the main thread running, so a reply lands meanwhile.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        // A repeated quit joins the existing hold: it neither asks the app
        // again, nor the modules, nor starts a fresh five-second deadline.
        if quitting?.holding == true { return .terminateLater }
        for w in windows where !w.closing && !w.session.beforeUnload() {
            relaunching = false
            w.front()
            return .terminateCancel
        }
        quitDecided = true
        // Every open window's session and every closed window still draining.
        let all = windows + closedForQuit
        for w in all { w.cancelCloseHold() }
        for w in windows { AgentLink.route(w.label, nil) }
        var seen = Set<ObjectIdentifier>()
        let sessions = all.map(\.session).filter { $0.state != .destroyed && seen.insert(ObjectIdentifier($0)).inserted }
        for session in sessions {
            session.willQuit()
            session.beginQuitDrain()
        }
        let hold = QuitHold(bound: 5, pending: { ExactSession.pumpQuitDrain(sessions, includeModuleQuit: true) },
                            end: { NSApp.reply(toApplicationShouldTerminate: true) })
        guard hold.hold() else { return .terminateNow }
        quitting = hold
        return .terminateLater
    }
    var quitting: QuitHold?
    var quitDecided = false
    var relaunching = false
    /// The quit is decided, however it came (⌘Q, the app menu, an Apple
    /// Event, SIGTERM, the last window closing): every session still live goes now,
    /// synchronously, so each native module's `destroy()` runs before the
    /// process ends ("destroyed with the session", LLP 1067.000 D3). The
    /// last window's session, closed, is left for this (`windowWillClose`);
    /// `destroy()` runs once in any case. The hold, if any, has ended.
    /// Each open window's frame is saved before its session is destroyed
    /// (`endFrameAutosave`).
    func applicationWillTerminate(_ notification: Notification) {
        for open in windows { open.window.endFrameAutosave() }
        for session in exact.sessions { session.destroy() }
        if relaunching {
            do { try ProcessRelaunch.start() }
            catch { fputs("exact: relaunch failed: \(error)\n", stderr) }
        }
    }
    func applicationDidFinishLaunching(_ notification: Notification) {
        ExactEnv.stamp("didFinishLaunching")
        // The session already exists and AppKit boots it inside this
        // callback, so launch is measured to this point.
        ExactLaunch.shared.didFinishLaunching(hidden: NSApp.isHidden)
        // A login item launches hidden: nobody has opened it until it is shown.
        if !NSApp.isHidden { ExactLaunch.shared.opened() }
        finishLaunching()
    }
    func applicationDidUnhide(_ notification: Notification) { ExactLaunch.shared.opened() }
    /// Launch Services brought something: a development link, or documents —
    /// a Finder double-click, an Open With, `open -a`, a second `mdview`
    /// while this one runs, or File ▸ Open Recent. A document arriving now is
    /// why the app comes forward; one that opens nothing leaves the window
    /// where it was.
    func application(_ application: NSApplication, open urls: [URL]) {
        var files: [URL] = []
        // @ref LLP 1038 D8 — Launch Services may batch cold or warm links.
        IncomingURLBatch.deliver(urls, development: { url in
            guard ExactDevelopmentLink.claims(url) else { return false }
            if !session.booted { launchDevelopmentURL = url }
            else { ExactDevelopmentLink.open(url); frontWindow()?.front() }
            return true
        }, webPage: session.isWebPageFile, document: { files.append($0) }, location: { url in
            // The first window's session may have closed with its window.
            let target = frontWindow() ?? openWindow()
            if target.session.openURL(url) { target.front() }
        })
        let documents = ExactDocuments.paths(of: files)
        if !session.booted { launchDocuments += documents; return }
        route(documents)
    }

    /// File ▸ New Window (⌘N) and the tab bar's +: an empty window with a
    /// session of its own, whether or not the app opens documents (LLP
    /// 1069.010 D4).
    @objc func newWindowForTab(_ sender: Any?) {
        guard ExactDocuments.launchMode == "navigate-new" else { return }
        openWindow(asTab: sender is NSWindow)
    }
}

let delegate = Delegate()
// Before the delegate is set: the methods of the host events this build takes, an app-wide one going to the
// front window's session (LLP 1133.001.000 D2).
ExactComposition.installHostEvents(on: exact, applicationDelegate: Delegate.self, sceneDelegate: nil, session: { frontWindow()?.session })
app.delegate = delegate

// A supervisor's SIGTERM follows the same cancellable quit as the menu.
// The signal handler does no AppKit work; the retained source runs
// on the main queue. A caught signal, unlike SIG_IGN, resets to the default
// when an executed helper starts, so the helper can still be terminated.
signal(SIGTERM) { _ in }
let quitSignal = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
quitSignal.setEventHandler {
    // terminateLater spins AppKit's modal loop. Leave the dispatch callback
    // first, so the main queue can deliver storage completions in that loop.
    RunLoop.main.perform(inModes: [.common]) {
        // AppKit may force a repeated terminate without asking the delegate.
        // The first request already owns the quit hold and its deadline.
        if delegate.quitting?.holding == true { return }
        app.terminate(nil)
    }
}
quitSignal.resume()

var planWatch: DispatchSourceTimer?
var devPlanPath: String?
var launchDocuments: [String] = []
nonisolated(unsafe) var readySent = false

// Delay both attachment and boot until Launch Services has delivered launch URLs.
// @ref LLP 1038 D5/D8
func finishLaunching() {
    ExactEnv.stamp("before boot")
    let tBoot = CACurrentMediaTime()
    // The dev loop (LLP 1007 §6, here): EXACT_DEV_PLAN names the plan the
    // resident compiler writes; when it changes, restart from it, state carried.
    // A URL instead of a path is the wire form (LLP 1023 Stage 1): the app URL,
    // resolved and re-fetched by the app's one connection (LLP 1031 D11).
    if let planPath = ExactEnv.environment["EXACT_DEV_PLAN"] {
        if planPath.hasPrefix("http://") || planPath.hasPrefix("https://") {
            exact.connect(planPath)
        } else {
            devPlanPath = planPath
            planWatch = ExactDevelopmentPlan(planPath).watch(exact)
        }
    }
    DevMenu.install(session: session, planPath: devPlanPath ?? ExactEnv.environment["EXACT_PLAN"], frameHealthContainer: window.contentView?.superview)
    // `SIGUSR1` saves the front window's trace (LLP 1142 D5).
    TraceSignal.install { DevMenu.session ?? session }

    // EXACT_PLAN=<file> boots that plan instead of the one baked into the
    // library — any compiled contract, no rebuild (smokes, fixtures).
    let bootError: String? = {
        // The view is not in the window yet, so its presenter has no size:
        // boot at the window's content layout size, which it reports once
        // attached. A zero viewport is refused (Runner(InvalidViewport)).
        let presented = session.viewportSize
        let size = presented.width > 0 && presented.height > 0 ? presented : window.contentLayoutRect.size
        let path = ExactEnv.environment["EXACT_PLAN"] ?? devPlanPath
        if let path, !ExactDevelopmentPlan(path).hasModule, let bytes = FileManager.default.contents(atPath: path) {
            planRefusal = session.boot(plan: bytes, size: size).error
            return planRefusal
        }
        // A plan with its module boots here as the launch generation; a refused one, the embedded plan.
        planRefusal = launchRefusal
        let error = session.booted ? session.bootError : session.boot(size: size).error
        return planRefusal ?? error
    }()
    // Boot the selected plan before attachment can auto-boot the embedded one.
    // A session mounts once, including its one autofocus attempt.
    firstWindow.attach()
    ExactEnv.stamp("contentView")
    let rustMs = session.rustMs
    let applyMs = session.applyMs
    let bootMs = session.bootMs
    // Its final style, then the frame it was left at — before a document
    // routed below can bring the window forward.
    firstWindow.coverChrome()
    if let frameName {
        window.setFrameUsingName(frameName)
        window.setFrameAutosaveName(frameName)
    }
    // Placed again at its final size, and over the frames AppKit restored.
    if agentScreen != nil {
        for w in windows where w === firstWindow || !AgentDisplay.holds(w.window) { AgentDisplay.place(w.window, offset: w === firstWindow ? agentSpread : .zero) }
    }
    // Becoming key can synchronously announce readiness. Initialize the guard
    // before ordering the window, not afterward (two stdin readers otherwise).
    if !launchDocuments.isEmpty {
        route(launchDocuments)
        launchDocuments.removeAll()
    }
    // The documents named on the command line, now that the first frame has
    // mounted the app's own nodes. Launch Services' route into a *running* app is
    // `application(_:open urls:)` above; a terminal's is this, and the two are
    // the same from here down — and a script's (`agent.mjs --open`), whose
    // driver names the whole command line. Not under the boot smoke, which
    // measures the app's own start. @ref LLP 1033 D3
    // An HTML file named here reaches a browser's template, as one Launch
    // Services brings does (`isWebPageFile`).
    if !smoke {
        var files: [URL] = []
        IncomingURLBatch.deliver(ExactDocuments.paths(in: CommandLine.arguments).map { URL(fileURLWithPath: $0) }, development: { _ in false },
                                 webPage: session.isWebPageFile, document: { files.append($0) }, location: { url in
            let target = frontWindow() ?? openWindow()
            if target.session.openURL(url) { target.front() }
        })
        route(ExactDocuments.paths(of: files))
    }
    firstWindow.coverChrome()
    // A launch with no window (LLP 1133.025 D6): made, not shown; its first
    // pixel is the first commit and its status items.
    let withoutWindow = LaunchKind.withoutWindow
    if withoutWindow {
        launchWithoutWindow()
    } else if keepsFrontmostApp {
        firstWindow.front()
    } else {
        window.makeKeyAndOrderFront(nil)
    }
    if let url = launchDevelopmentURL {
        launchDevelopmentURL = nil
        DispatchQueue.main.async { ExactDevelopmentLink.open(url) }
    }
    ExactEnv.stamp("makeKeyAndOrderFront")
    if !withoutWindow && !keepsFrontmostApp { app.activate(ignoringOtherApps: true) }
    ExactEnv.stamp("activate")

    /// Agent mode: the driver owns the process from here — one JSON line in,
    /// one out. `ready` goes out once the first frame is applied and the window
    /// ordered front; an accessory app's window is not key until something
    /// asks, and a `type` asks (`AgentMac`).

    if ExactEnv.agentCarried {
        DispatchQueue.main.async { agentReady() }
    }
    if smoke {
        print("boot \(String(format: "%.1f", bootMs)) ms; \(session.viewCount) views; root \(Int(session.rootSize.width))x\(Int(session.rootSize.height)); error \(bootError ?? "none")")
        print("startup: exec→main \(execToMainMs.map { String(format: "%.1f", $0) } ?? "?") ms; main→NSApplication \(String(format: "%.1f", appReadyMs)) ms; →window \(String(format: "%.1f", (tBoot - ExactEnv.t0) * 1000 - appReadyMs)) ms")
        print("phases: process→boot \(String(format: "%.1f", (tBoot - ExactEnv.t0) * 1000)) ms; runner+layout \(String(format: "%.1f", rustMs)) ms of which \(session.measureCount) text measurements (\(session.measureHits) cached) \(String(format: "%.1f", session.measureSeconds * 1000)) ms in CoreText; apply \(String(format: "%.1f", applyMs)) ms")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) {
            print("painted \(session.firstDrawMs.map { String(format: "%.1f", $0) } ?? "?") ms")
            print("stamps: " + ExactEnv.stamps.map { "\($0.0) \(String(format: "%.1f", $0.1))" }.joined(separator: " · ") + " · first layout \(session.firstLayoutMs.map { String(format: "%.1f", $0) } ?? "?") · first draw \(session.firstDrawMs.map { String(format: "%.1f", $0) } ?? "?")")
            print("observe: \(ExactLaunch.shared.smokeLine())")
            print("gpu: \(session.gpuStatus)")
            print("web: \(session.webStatus)")
            print("smoke ok")
            exit(0)
        }
    }
}

/// A launch with no window (LLP 1133.025 D6): something must reach the app.
/// The Dock's reopen does for a regular app; an accessory app has only its
/// status items, so where none is placed once the data's first commit has
/// settled, or when the last goes while the window is hidden, the window
/// shows.
func launchWithoutWindow() {
    session.presentWithoutWindow(window)
    let reach = {
        guard LaunchKind.accessory, !firstWindow.closing, !window.isVisible, !session.placesStatusItems else { return }
        session.log("no-window launch: nothing reaches the app; window shown")
        firstWindow.front()
    }
    session.onStatusItemsPlaced = { placed in if !placed { reach() } }
    NotificationCenter.default.addObserver(forName: ExactSession.dataActivated, object: session, queue: .main) { _ in reach() }
}

/// A refused EXACT_PLAN: attaching the view then boots the embedded plan,
/// which clears the session's error, but the driver asked for this one.
nonisolated(unsafe) var planRefusal: String?
func agentReady() {
    guard ExactEnv.agentCarried, !readySent else { return }
    readySent = true
    AgentLink.reply(["ready": true, "boot": session.bootMs, "views": session.viewCount, "error": planRefusal ?? session.bootError ?? session.nativeArtifactFailure ?? NSNull()])
    AgentLink.startStdio(sessions: [("main", session)])
}
ExactEnv.stamp("run")
app.run()
