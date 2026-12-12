// A launch URL (`openURL` before boot) the app cannot hear is said once,
// as a URL arriving while it runs is (`navigate refused: …`): an app with
// no navigation root otherwise drops it without a word.
//
// @ref LLP 1038 D8
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif
import CExact
import Foundation
import UniformTypeIdentifiers

/// Where a launch opened, which a split folded at its first frame shows (LLP 1127 D4).
package enum OpenedAt {
    /// The manifest's start location, which no act or link chose.
    case start
    /// A place a link or the routes' `launch=` named (LLP 1038 D5).
    case named
}

extension ExactSession {
    /// @ref LLP 1038 D8/D11 — pre-boot URLs are launch facts; the adapter consumes development links first.
    @discardableResult public func openURL(_ url: URL) -> Bool {
        guard state != .destroyed else { return false }
        return openIncoming(incomingLocation(url))
    }
    /// A link the reader followed — a `link href`, a text run's `href`, a
    /// Markdown link. A path naming one of the app's routes is a location
    /// for the navigation root, as the web's same-document link is (LLP 1038
    /// §7); anything else — a page, a file beside a document — is the
    /// containing app's to open (`openURL`).
    @discardableResult public func follow(_ href: String, target: String? = nil) -> Bool {
        guard state != .destroyed, !href.isEmpty else { return false }
        let href = resolvedHref(href)
        if href.hasPrefix("/"), !href.hasPrefix("//"), booted, runtime.routeMatches(href) { return navigate(href, target: target) }
        delegate?.exactSession(self, command: "openURL", args: [href])
        return true
    }
    /// `followed`: a person followed a link to it, so it applies as their input.
    /// `external`: arrived from outside the app (universal link, custom scheme,
    /// push tap, shortcut, or agent URL open; LLP 1038 D8), so the Rust router's
    /// `external=` policy governs it.
    @discardableResult public func navigate(_ location: String, followed: Bool = false, external: Bool = false) -> Bool {
        guard state != .destroyed, booted else { return false }
        let location = Self.stripShareIdParam(location).replacingOccurrences(of: "\0", with: "")
        let go = { [self] () -> Batch? in
            if external {
                return runtime.navigate(navigationRoot?.id ?? 0, "\0" + location, now: now())
            }
            if let node = navigationRoot { return runtime.navigate(node.id, location, now: now()) }
            if runtime.routeMatches(location) { return runtime.hostGo(location, now: now()) }
            log("navigate refused: no navigation root handler or matching route")
            return nil
        }
        // A link a row of a split's list followed is that row's press, which navigates (`Batch.splitPress`)
        let row = followed ? pressSplitRow.map { SplitPress(row: $0.row, list: $0.list, writesRouter: true, item: $0.item) } : nil
        if followed { return applyInput { go().map { var batch = $0; batch.splitPress = row; return batch } }.map { $0.error == nil } ?? false }
        guard let batch = go() else { return false }
        apply(batch)
        return batch.error == nil
    }

    /// The location the agent's `type <root> <text>` delivers: a path as
    /// written, and a URL with a scheme as the system's would arrive
    /// (`openURL`), so a drive opens a deep link without iOS's "Open in …?"
    /// confirmation that `simctl openurl` raises.
    func typedLocation(_ text: String) -> String {
        guard !text.hasPrefix("/"), let url = URL(string: text), url.scheme != nil else { return text }
        return incomingLocation(url)
    }

    func incomingLocation(_ url: URL) -> String {
        let href = url.absoluteString
        if isWebPageFile(url), let template = webTemplate, let location = runtime.protocolLocation(of: href, protocol: "file", template: template) {
            return location
        }
        return protocolHandlers.lazy.compactMap { handler in
            guard let name = handler["protocol"], let template = handler["url"] else { return nil }
            return self.runtime.protocolLocation(of: href, protocol: name, template: template)
        }.first ?? runtime.location(of: appRelativeURL(url))
    }

    private func appRelativeURL(_ url: URL) -> String {
        guard let base = webMount["base"], base != "/",
              let origin = webMount["origin"].flatMap(URL.init(string:)),
              let scheme = url.scheme?.lowercased(), ["http", "https"].contains(scheme),
              scheme == origin.scheme?.lowercased(), url.host?.lowercased() == origin.host?.lowercased(),
              (url.port ?? (scheme == "https" ? 443 : 80)) == (origin.port ?? (scheme == "https" ? 443 : 80)),
              var parts = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return url.absoluteString }
        let path = parts.percentEncodedPath
        if path == String(base.dropLast()) { parts.percentEncodedPath = "/" }
        else if path.hasPrefix(base) { parts.percentEncodedPath = "/" + path.dropFirst(base.count) }
        else { return url.absoluteString }
        return parts.string ?? url.absoluteString
    }

    /// The `https` handler's template, when the app claims the web's links
    /// (a Mac browser, LLP 1030 D2).
    var webTemplate: String? {
        protocolHandlers.first { $0["protocol"]?.lowercased() == "https" }?["url"]
    }

    /// Whether `url` is an HTML file Launch Services brought to a browser
    /// (Finder's Open With, a double-click once the app owns HTML): it
    /// arrives at the `https` template as its `file:` URL, as a page does in
    /// Safari, unless the app's own `file_handlers` take it.
    package func isWebPageFile(_ url: URL) -> Bool {
        guard url.isFileURL, webTemplate != nil else { return false }
        #if os(macOS)
        if ExactDocuments.accepts(url) { return false }
        #endif
        let type = (try? url.resourceValues(forKeys: [.contentTypeKey]).contentType) ?? UTType(filenameExtension: url.pathExtension)
        return type.map { t in [UTType.html, UTType("public.xhtml")].contains { $0.map(t.conforms(to:)) ?? false } } ?? false
    }

    /// A notification's location and a host URL share the cold and warm
    /// incoming-route path, without requiring a URL scheme.
    @discardableResult package func openLocation(_ incoming: String) -> Bool {
        guard state != .destroyed else { return false }
        return openIncoming(runtime.location(of: incoming))
    }

    /// The manifest's `start_url` when it is not the root, which the Apple
    /// build bakes as `ExactStartURL` (W3C App Manifest).
    nonisolated(unsafe) static var startLocation = ExactEnv.appMetadata["ExactStartURL"] as? String

    /// A launch no link started opens at the start location, on either
    /// boot, unless the routes' `launch=` names a place (LLP 1038 D5). A
    /// session already booted is not navigated: a restart (the dev menu's)
    /// boots again at the launch location the bridge keeps.
    func openStartLocation() {
        if !booted, launchLocation == nil, let start = Self.startLocation {
            runtime.start(Self.incoming(start))
            openedAt = .start
        }
    }

    /// Strips `_exact_share` from non-claim incoming URLs so external links
    /// can never forge or reuse a live share's launch token (LLP 1133.024 D3).
    /// Normalizes leading/trailing control characters and removes `\t`, `\n`, `\r`
    /// first (matching `route/src/location.rs::clean`) so URL normalization can
    /// never reassemble `_exact_share`.
    static func stripShareIdParam(_ location: String) -> String {
        let scalars = location.unicodeScalars
            .drop(while: { $0.value <= 0x20 })
            .reversed()
            .drop(while: { $0.value <= 0x20 })
            .reversed()
            .filter { $0.value != 0x09 && $0.value != 0x0A && $0.value != 0x0D }
        // Split strictly on ASCII Unicode scalars (never Swift Character grapheme
        // clusters) so a combining mark after `?`, `#`, `&`, or `=` cannot hide it.
        let hashIdx = scalars.firstIndex(of: UnicodeScalar("#"))
        let beforeFrag = hashIdx.map { scalars[..<$0] } ?? scalars[...]
        let fragment = hashIdx.map { String(String.UnicodeScalarView(scalars[$0...])) } ?? ""
        guard let qIdx = beforeFrag.firstIndex(of: UnicodeScalar("?")) else { return location }
        let query = beforeFrag[beforeFrag.index(after: qIdx)...]
        var changed = false
        var kept: [String] = []
        for pair in query.split(separator: UnicodeScalar("&"), omittingEmptySubsequences: true) {
            let eqIdx = pair.firstIndex(of: UnicodeScalar("="))
            let keyScalars = eqIdx.map { pair[..<$0] } ?? pair[...]
            let key = String(String.UnicodeScalarView(keyScalars))
            let decoded = key.replacingOccurrences(of: "+", with: " ").removingPercentEncoding ?? key
            if decoded == "_exact_share" {
                changed = true
            } else {
                kept.append(String(String.UnicodeScalarView(pair)))
            }
        }
        guard changed else { return location }
        let base = String(String.UnicodeScalarView(beforeFrag[..<qIdx]))
        return kept.isEmpty ? base + fragment : base + "?" + kept.joined(separator: "&") + fragment
    }

    /// An incoming location as it opens: without `_exact_share`, and without
    /// NUL, which the bridge reads as marking an internal location.
    static func incoming(_ location: String) -> String {
        stripShareIdParam(location).replacingOccurrences(of: "\0", with: "")
    }

    /// Before boot the first incoming location is the launch location and
    /// later ones navigate in order after it; afterwards each is one event.
    func openIncoming(_ location: String, external: Bool = true) -> Bool {
        let location = Self.incoming(location)
        if !booted {
            if launchLocation == nil {
                runtime.launch(external ? location : "\0" + location)
                launchLocation = location
                openedAt = .named
            } else {
                pendingLaunchLocations.append(location)
            }
            return true
        }
        #if os(iOS)
        let finish = presenter.navigation.beginSearchNavigation()
        defer { finish?() }
        #endif
        return navigate(location, external: external)
    }

    /// The window this session runs in, told before boot (LLP 1030.004
    /// D2): its name, which the page's `name` reads (`main` untold), and,
    /// rooted, a router that launches at `location`'s screen alone, a
    /// window opened at a route, presented without the window's sidebar.
    public func launchWindow(name: String, at location: String?, rooted: Bool) {
        guard !booted, state != .destroyed else { return }
        runtime.launchWindow(name, rooted: rooted)
        #if os(macOS)
        presenter.sidebar.rooted = rooted
        #endif
        if let location { _ = openIncoming(location, external: false) }
    }

    /// A link that targets this rooted window from elsewhere at another
    /// location: that screen becomes its only visit (LLP 1030.004 D2), as
    /// the person's input. The host has asked `beforeUnload` first.
    @discardableResult public func reroot(_ location: String) -> Bool {
        guard state != .destroyed, booted else { return false }
        let location = Self.stripShareIdParam(location)
        return applyInput { runtime.hostRoot(location, now: now()) }?.error == nil
    }

    /// The selected visit's location, `nil` before the first route commit.
    public var location: String? {
        guard let url = routerOp?["url"] as? String else { return nil }
        let fragment = routerOp?["fragment"] as? String ?? ""
        return fragment.isEmpty || url.contains("#") ? url : url + "#" + fragment
    }

    /// Whether the selected visit is at `location`: its location, or its
    /// url when `location` names no fragment.
    public func shows(_ location: String) -> Bool {
        guard let shown = self.location else { return false }
        return shown == location || !location.contains("#") && routerOp?["url"] as? String == location
    }

    /// Whether this session is presented in the focused window on screen
    /// (LLP 1133.004 §9 P5). Must be read on the main thread.
    package func isFocusedWindow(appActive: Bool) -> Bool {
        assert(Thread.isMainThread)
        guard acceptsRouting, booted else { return false }
        guard let page = view?.window ?? presenter.viewport.window else { return false }
        // The page shows nothing where its viewport is hidden, at zero opacity,
        // clipped away or painted over, though its window can stay key: an
        // embedded view scrolled out of its container, or a Mac window at
        // zero opacity (`setWindowOpacity(0)`), which its views do not carry.
        guard let seen = presenter.viewport.visibleInWindow, !isPaintedOver(seen, in: page) else { return false }
        #if os(macOS)
        if page.alphaValue <= 0 { return false }
        #else
        if isCovered(in: page) { return false }
        #endif
        if PageFacts.substituted {
            guard !PageFacts.hidden, PageFacts.agent.hasFocus else { return false }
            #if os(macOS)
            guard !page.isMiniaturized, !PageFacts.hiddenForClose(page), !PageFacts.isUnshown(page) else { return false }
            if let key = NSApp.keyWindow { return presenter.hosts(key) }
            return page.isVisible
            #else
            return !page.isHidden && page.isKeyWindow
            #endif
        }
        #if os(macOS)
        // A window stays key and visible under an opaque floating panel that covers it all.
        let key = pageWindow ?? page
        guard appActive, !NSApp.isHidden, page.isVisible, !page.isMiniaturized, !PageFacts.hiddenForClose(page),
              !PageFacts.isUnshown(page), page.screenOcclusionState.contains(.visible),
              key.screenOcclusionState.contains(.visible) else { return false }
        return key.isKeyWindow
        #else
        guard appActive, !PageFacts.hidden, !page.isHidden, page.isKeyWindow else { return false }
        if let scene = page.windowScene { return scene.activationState == .foregroundActive }
        return true
        #endif
    }

    /// Whether a view the session does not own paints over all of `seen`, the
    /// part of its viewport that shows (window coordinates): one an embedder
    /// lays over the session's view, or over a view that holds it, without
    /// presenting a controller. On the Mac the walk ends at the window's
    /// content view, whose siblings are the window's frame.
    private func isPaintedOver(_ seen: CGRect, in window: Window) -> Bool {
        #if canImport(UIKit)
        let top: UIView? = window
        let own = presenter.surfaces().map(\.view)
        #else
        let top = window.contentView
        let own: [NSView] = []
        #endif
        var at: PlatformView = presenter.viewport
        if let view { at = view }
        while at !== top, let parent = at.superview {
            let above = parent.subviews.drop { $0 !== at }.dropFirst()
            if above.contains(where: { paintsOver($0, seen, apartFrom: own) }) { return true }
            at = parent
        }
        return false
    }

    #if canImport(UIKit)
    /// Whether a controller presented over the page covers it: the window's
    /// topmost presentation holds none of this session's surfaces. UIKit
    /// keeps the page in its window under a controller presented full screen
    /// over it (`.overFullScreen`), where the page's views alone say it
    /// shows. A route, dialog or popover the session presents is one of its
    /// surfaces; an alert, a share sheet or an embedder's controller is not.
    private func isCovered(in window: UIWindow) -> Bool {
        guard let top = window.topPresentation, top !== window.rootViewController else { return false }
        let over: UIView = top.view
        return !presenter.surfaces().contains { $0.view.isDescendant(of: over) }
    }
    #endif

    /// Whether a push's tap would open the visit this session shows as it is
    /// (LLP 1133.004 §9 P5), given `location`, its `navigate` as the tap reads
    /// it (`pushLocation(of:answer:)`). The router change the presenter
    /// applied last decides: the route table admits an external entry there
    /// unchanged, the tap reaches that visit, and `location`'s path and query
    /// are its own. The tap goes to the navigation root's `navigate`, and
    /// with no root only to a declared route, never `notfound` (kind 72; LLP
    /// 1038 §7). Main thread.
    package func showsPushLocation(_ location: String) -> Bool {
        assert(Thread.isMainThread)
        guard acceptsRouting, booted, let op = routerOp, op["external"] as? Bool == true,
              let shown = op["url"] as? String,
              navigationRoot != nil || !(op["pattern"] as? String ?? "").isEmpty else { return false }
        return Self.incoming(location).prefix { $0 != "#" } == shown.prefix { $0 != "#" }
    }

    /// A push's `navigate` as its tap reads it (the router's `location_of`),
    /// read on the owner after the work queued before it and never waited
    /// for: `answer` runs on the main thread with it, or with nil for a
    /// runtime destroyed or replaced since (`askLater`).
    package func pushLocation(of navigate: String, answer: @escaping (String?) -> Void) {
        runtime.askLater(exact_location_of, navigate) { location, _, _ in
            DispatchQueue.main.async { answer(location) }
        }
    }

    /// Where a link to one of the app's paths goes by its `target` (LLP
    /// 1030.004 D1): `nil` in place (none, empty, `_self`, `_parent`, `_top`,
    /// matched ASCII case-insensitively), else `_blank` or a window's name.
    /// A name that starts with `_` and is no keyword is `_blank`: such a
    /// window has no name another link could find.
    static func window(of target: String?) -> String? {
        guard let target, !target.isEmpty else { return nil }
        guard target.hasPrefix("_") else { return target }
        switch target.lowercased() {
        case "_self", "_parent", "_top": return nil
        default: return "_blank"
        }
    }

    /// A link to `location`, one of the app's paths: into the window its
    /// `target` names where the host opens windows (`openWindow`), else in
    /// place, as a browser without windows does.
    func navigate(_ location: String, target: String?) -> Bool {
        guard let window = Self.window(of: target), let openWindow, booted, runtime.routeMatches(location) else { return navigate(location, followed: true) }
        openWindow(location, window, false)
        return true
    }

    /// A fragment refers to the visit shown (LLP 1153 D5), and stays as written where none is.
    private func resolvedHref(_ href: String) -> String {
        guard href.hasPrefix("#"), let shown = routerOp?["url"] as? String else { return href }
        return String(shown.prefix { $0 != "#" }) + href
    }

    func presentRoutePanel(_ args: [Any]) {
        guard let openPanel else { return log("panel unsupported: this host does not present route panels") }
        guard args.count == 2, let href = args[0] as? String, let target = args[1] as? String, !target.isEmpty,
              target != "main", !target.hasPrefix("_"), !target.isUnnamedWindowLabel else {
            return log("panel refused: expected an app route and a named secondary window")
        }
        let location = resolvedHref(href)
        guard location.hasPrefix("/"), !location.hasPrefix("//"), runtime.routeMatches(location) else {
            return log("panel refused: expected an app route")
        }
        openPanel(location, target)
    }

    /// The view that hears `navigate`: the navigation root (LLP 1038 D8).
    package var navigationRoot: NodeView? {
        presenter.views.values.first { $0.props["navigationBack"] != nil && $0.handlers.contains("navigate") }
    }

    /// The platform's Back from a route with no authored Back control: the
    /// location beneath, to the root it came from (LLP 1115 D5), as a
    /// popstate is to the web's. The platform's Back and Forward, here and
    /// below, are a person's input, so each applies as one (`applyInput`).
    package func navigate(_ location: String, at root: NodeView) {
        guard state != .destroyed, booted, presenter.views[root.id] === root, root.handlers.contains("navigate") else { return }
        applyInput(runtime.navigate(root.id, location, now: now()))
    }

    /// The platform's Back from a route with no authored Back control under
    /// a root with no `navigate` handler: the runner's own `back` (LLP 1115 D5).
    package func hostBack(_ key: String) {
        guard state != .destroyed, booted else { return }
        applyInput { runtime.hostBack(key, now: now()) }
    }

    /// The platform's Forward, keeping its direction through the commit.
    package func hostForward(at root: NodeView) {
        guard state != .destroyed, booted, presenter.views[root.id] === root else { return }
        applyInput(runtime.hostForward(root.id, now: now()))
    }

    /// Complete a native history jump without intermediate route commits.
    package func hostBack(from source: String, to destination: String) {
        guard state != .destroyed, booted else { return }
        applyInput { runtime.hostBack(from: source, to: destination, now: now()) }
    }

    /// After the first frame: a launch location that matched no route and
    /// has no navigation root to hear it is journaled, then forgotten.
    func refuseUnheardLaunch() {
        defer { launchLocation = nil; deliverPendingLaunchLocations() }
        guard let location = launchLocation, navigationRoot == nil, !runtime.routeMatches(location) else { return }
        log("launch URL refused: no navigation root handler (\(location))")
    }

    func deliverPendingLaunchLocations() {
        let locations = pendingLaunchLocations
        pendingLaunchLocations = []
        for location in locations { _ = navigate(location, external: true) }
    }
}

/// The adapter's URL batch entry. Each callback runs before the next URL.
/// A file is a document unless `webPage` says it is a page for a browser's
/// links (`isWebPageFile`).
package enum IncomingURLBatch {
    package static func deliver(_ urls: [URL], development: (URL) -> Bool, webPage: (URL) -> Bool = { _ in false },
                                document: (URL) -> Void, location: (URL) -> Void) {
        for url in urls {
            if url.isFileURL, !webPage(url) { document(url) }
            else if url.isFileURL || !development(url) { location(url) }
        }
    }
}

extension String {
    package var isUnnamedWindowLabel: Bool {
        guard hasPrefix("window-") else { return false }
        let digits = utf8.dropFirst(7)
        return !digits.isEmpty && digits.allSatisfy { (48...57).contains($0) }
    }
}

/// Whether `view`, or a view inside it, paints over all of `seen` (window
/// coordinates): it covers `seen`, shows, and fills its bounds with a
/// background that is not clear. A clear view paints nothing itself, so the
/// views inside it that cover `seen` are asked in turn. A view that holds one
/// of `own`, the session's surfaces, is the session's and covers nothing.
/// Past 64 views that cover `seen` the answer is yes, which presents the push.
private func paintsOver(_ view: PlatformView, _ seen: CGRect, apartFrom own: [PlatformView]) -> Bool {
    let covers = { (v: PlatformView) in v.convert(v.bounds, to: nil).contains(seen) }
    var pending = covers(view) ? [view] : []
    for _ in 0..<64 {
        guard let v = pending.popLast() else { return false }
        guard !v.isHidden, v.alphaValue > 0, !own.contains(where: { $0.isDescendant(of: v) }) else { continue }
        if v.fillsWithBackground { return true }
        pending.append(contentsOf: v.subviews.filter(covers))
    }
    return true
}

#if canImport(UIKit)
private typealias Window = UIWindow
private extension UIView {
    var alphaValue: CGFloat { alpha }
    /// `isOpaque` is no promise on UIKit, where it defaults to true.
    var fillsWithBackground: Bool { (layer.backgroundColor?.alpha ?? 0) > 0 }
}
#else
private typealias Window = NSWindow
private extension NSView {
    var fillsWithBackground: Bool { isOpaque || (layer?.backgroundColor?.alpha ?? 0) > 0 }
}
#endif
