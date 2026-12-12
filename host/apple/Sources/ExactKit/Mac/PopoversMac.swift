// @ref LLP 1115.002 D7.3 — a popover that is not a menu is an `NSPopover`.
// A popover whose rows are a menu's is the `NSMenu` it was (MenusMac.swift),
// and one in the alert shape the alert (AlertsMac.swift). Any other is
// AppKit's popover: a window of its own beside its invoker, with AppKit's
// arrow, material and shadow, which may leave the window it was opened in
// (the painted one was clipped to it). The popover's own subtree moves into
// it, as a dialog's into its sheet (SheetsMac.swift), laid out in a
// containing block that is a maximum on each axis, and the popover's content
// size is what comes back.
//
// Measured first, in a window really made key (macOS 27.0.1;
// `~/audits/exact2-no-tells-2026-10-11/mac-sheets/`):
// - Its window is its content plus 13 points a side, the arrow inside that
//   margin; AppKit moves it to another edge when the one asked for has no
//   room on the screen.
// - It takes the keyboard: its first text field holds the caret as it
//   arrives, Tab stays inside it, and the window under it keeps its own
//   first responder, which has the keyboard again when the popover closes.
// - `.transient` closes on Escape, on a click anywhere else (the click
//   still reaches what it was on), when another window becomes key and when
//   the app is no longer active; a click on the button it is anchored to
//   closes it and does not press that button. `.applicationDefined` closes
//   for none of those.
//
// So `popover="auto"` is `.transient` and `popover="manual"` (including any
// computed word outside HTML's four) is `.applicationDefined`. `popover="hint"`
// stays painted in the window it was shown in (`wantsWindow`): an `NSPopover`
// takes the keyboard and a `.transient` one closes when another window becomes
// key, so presenting a hint as one would close the `auto` popover under it.
// What the page's own rules close (Escape after the `key` handlers, a click
// outside as the driver sends one, the invoker's toggle, a batch that takes
// the popover or its invoker away) still closes it, through the same door as
// before; what AppKit closes itself closes the page's popover with it. The
// edge is the popover's `position-area`: above for `top`, beside for `right`,
// below otherwise; one whose author wrote `left` or `top` points at that
// point of the viewport instead (LLP 1021 D2), as a hand-built app points one
// at a click. Its margin on the side that faces its invoker stands between
// the two (AppKit's popover has none of its own, so the rectangle it is
// anchored to is moved out by it); the popover itself is the size of its
// border box.
//
// A popover that holds an open modal dialog stays beneath it and takes no
// mouse. AppKit closes a transient popover when the sheet's window becomes
// key, so an auto popover is `.applicationDefined` while a modal is over it,
// and its window is key again before it is transient again (measured in a
// window really made key, macOS 27.2.1).
//
// The driver's own chrome (`--chrome agent`) paints it in the top layer as
// before, and a menu's shape is painted there under either chrome: over the
// page, or in the sheet of the dialog its invoker is in. A painted menu
// whose author wrote no surface stands on AppKit's menu panel
// (`paintedMenuRadius`).
#if os(macOS)
import AppKit

/// One popover as AppKit shows it: the `NSPopover`, the view that holds the
/// subtree, and where the subtree goes back to.
final class NativePopover: NSObject, NSPopoverDelegate {
    let popover = NSPopover()
    let content = BlockView(frame: .zero)
    weak var host: MenuHost?
    weak var node: NodeView?
    /// The popover's box in the page, for its return.
    let home: NSRect
    private(set) var finished = false
    var window: NSWindow? { content.window }

    init(host: MenuHost, node: NodeView, home: NSRect) {
        self.host = host; self.node = node; self.home = home
        super.init()
        let controller = NSViewController()
        content.frame = NSRect(origin: .zero, size: home.size)
        controller.view = content
        popover.contentViewController = controller
        popover.contentSize = home.size
        popover.delegate = self
    }
    enum Anchor {
        case view(NSView, NSRect, NSRectEdge)
        case toolbar(NSToolbarItem)
    }
    /// Where it points while shown, by its margins (the gap to its invoker):
    /// the view it was shown against, and the rectangle for given margins in it.
    var positioning: (view: NSView, rect: (PositionArea.Margins) -> NSRect)?
    var resolveAnchor: ((PositionArea.Margins, NSRectEdge) -> Anchor?)?
    var margins = PositionArea.Margins()
    var edge: NSRectEdge = .maxY
    private weak var anchoredToolbarItem: NSToolbarItem?
    private var anchoredPreferredEdge: NSRectEdge?

    /// Places the popover at its current margins and `position-area` edge,
    /// updating `positioningRect` in place when only the rectangle moves and
    /// re-showing without animation when the edge, anchor view or toolbar
    /// attachment changes while shown.
    func applyAnchor(margins: PositionArea.Margins, edge: NSRectEdge, initial: Bool = false) {
        guard let target = resolveAnchor?(margins, edge) else { return }
        self.margins = margins
        self.edge = edge
        switch target {
        case .toolbar(let item):
            positioning = nil
            if !initial, popover.isShown, anchoredToolbarItem === item { return }
            anchoredToolbarItem = item
            anchoredPreferredEdge = nil
            reopenAnchor(initial: initial) { popover.show(relativeTo: item) }
        case .view(let at, let rect, let preferred):
            let sameAnchor = !initial && popover.isShown && anchoredToolbarItem == nil
                && positioning?.view === at && anchoredPreferredEdge == preferred
            positioning = (at, { [weak self] m in
                guard case .view(_, let r, _)? = self?.resolveAnchor?(m, edge) else { return rect }
                return r
            })
            if sameAnchor {
                if popover.positioningRect != rect { popover.positioningRect = rect }
                return
            }
            anchoredToolbarItem = nil
            anchoredPreferredEdge = preferred
            reopenAnchor(initial: initial) { popover.show(relativeTo: rect, of: at, preferredEdge: preferred) }
        }
    }

    private func reopenAnchor(initial: Bool, _ show: () -> Void) {
        guard !initial, popover.isShown else { show(); return }
        let wasAnimated = popover.animates
        let oldWindow = window
        let focused = oldWindow.flatMap { host?.focusOwner($0) }
        let selection = (oldWindow?.firstResponder as? NSTextView)?.selectedRange()
        let wasKey = oldWindow?.isKeyWindow == true
        popover.animates = false
        show()
        popover.animates = wasAnimated
        if let destination = window, popover.isShown {
            if wasKey { destination.makeKey() }
            if let focused, host?.focusOwner(destination) !== focused, !focused.isHiddenOrHasHiddenAncestor {
                destination.makeFirstResponder(focused)
                if let selection, let editor = destination.firstResponder as? NSTextView { editor.setSelectedRange(selection) }
            }
        }
    }

    /// Its margins changed while shown: the gap to its invoker follows.
    func reanchor(_ margins: PositionArea.Margins) {
        let edge = node.map { MenuHost.edge(PositionArea.of($0)) } ?? self.edge
        guard margins != self.margins || edge != self.edge else { return }
        if popover.isShown { applyAnchor(margins: margins, edge: edge) }
        else { self.margins = margins; self.edge = edge }
    }
    /// Its insets or `position-area` changed while shown (LLP 1021 D2): it
    /// points at the new point, edge or anchor.
    func repoint() {
        guard popover.isShown, let node else { return }
        applyAnchor(margins: PositionArea.margins(of: node), edge: MenuHost.edge(PositionArea.of(node)))
    }
    /// The content's size, as layout returned it.
    func fit(_ size: CGSize) {
        guard size.width > 0, size.height > 0, popover.contentSize != size else { return }
        popover.contentSize = size
    }
    /// AppKit is closing the popover: capture an invoker click now while
    /// `NSApp.currentEvent` is still the dismissing mouse-down, before any
    /// close animation defers `popoverDidClose`.
    func popoverWillClose(_ notification: Notification) { host?.willClose(self) }
    /// AppKit has taken the popover away: its own close, or this host's.
    func popoverDidClose(_ notification: Notification) { host?.closed(self) }
    /// The subtree goes back under its authored parent, where the kernel
    /// lays it out again. Once.
    func finish() {
        guard !finished else { return }
        finished = true
        host?.leaving.removeAll { $0 === self }
        guard let presenter = host?.presenter, let node else { return }
        if presenter.views[node.id] === node { node.frame = home }
        presenter.blocks.release(node)
    }
}

extension MenuHost {
    func wantsWindow(_ pop: NodeView) -> Bool {
        pop.popoverKind != .hint && pop.style["position_try_fallbacks"] == nil && !pop.usesAnchorCard && !painted
            && !(paintsMenus && (isMenuShaped(pop) || isConfirmation(pop)))
    }

    func paint(_ entry: Entry, in window: NSWindow) {
        entry.layer.autoresizingMask = [.width, .height]
        layerHost(entry, in: window)?.addSubview(entry.layer)
        entry.layer.setPaintForeground()
        entry.layer.addSubview(entry.popover)
        entry.popover.isHidden = false
        entry.popover.updateMaterial()
    }

    /// The view that owns a painted popover's layer: its invoker's split
    /// pane, page or sheet. `layout` moves the layer when that changes (a
    /// split collapsing takes the route back into the page).
    func layerHost(_ entry: Entry, in window: NSWindow?) -> NSView? {
        guard let presenter else { return nil }
        if let pane = presenter.navigation.stackSplit.pane(holding: entry.source) { return pane }
        guard let window else { return nil }
        return window === presenter.viewport.window ? presenter.viewport : window.contentView ?? presenter.viewport
    }

    /// Places each painted popover's layer in its owner and the popover in it, at its anchor.
    package func layout() {
        guard let presenter else { return }
        // Each owner's painted layers stay last among its views in the order
        // they opened, with the backdrops of the dialogs painted there: a
        // dialog over the popover that holds it, a popover over the dialog
        // it opened from. A layer moved to a new owner (a split ending), or
        // a route mounted after it in the pane, is put back on top and
        // ranked among its owner's (its depth was its old owner's).
        let painted = entries.filter { $0.menu == nil && $0.native == nil }
        var hosts: [NSView] = []
        for entry in painted {
            // One opened with no invoker (`showPopover(id)`) stays where it is while that window is still hosted,
            // and moves with its authored parent when its `NSPopover` window was dismissed.
            let targetWindow = entry.source?.window
                ?? entry.layer.window.flatMap { presenter.hosts($0) ? $0 : nil }
                ?? paintWindow(entry.popover, from: nil)
            guard let host = layerHost(entry, in: targetWindow) ?? entry.layer.superview else { continue }
            if entry.layer.superview !== host { host.addSubview(entry.layer); entry.layer.setPaintForeground() }
            if !hosts.contains(where: { $0 === host }) { hosts.append(host) }
        }
        for host in hosts {
            let popovers = painted.filter { $0.layer.superview === host }.map { ($0.order, $0.layer as NSView) }
            let backdrops = presenter.dialogs.entries.filter { $0.backdrop.superview === host }.map { ($0.order, $0.backdrop as NSView) }
            let layers = (popovers + backdrops).sorted { $0.0 < $1.0 }.map(\.1)
            if !zip(host.subviews.suffix(layers.count), layers).allSatisfy({ $0 === $1 }) {
                for layer in layers { host.addSubview(layer) }
                PaintOrder.changed(host)
            }
        }
        for entry in painted {
            entry.layer.frame = entry.layer.superview?.bounds ?? presenter.viewport.bounds
            presenter.zoomOverPage(entry.layer)
            let anchor: NSRect = entry.source.map { self.anchor($0, in: entry.layer, run: entry.run) } ?? .zero
            var box = entry.frame
            // The page scrolls under a layer in its own window; a sheet's layer is its own extent.
            let document = presenter.viewport.documentView.flatMap { $0.window != nil && $0.window === entry.layer.window ? $0 : nil }
            let page = document.map { $0.convert($0.bounds, to: entry.layer) } ?? entry.layer.bounds
            if entry.anchorFlip != nil {
                if let placed = layoutAnchorCard(entry) { box = placed }
            } else if entry.sourced {
                // Sized in its option's region, as the web's (PopoverRegion.swift).
                // A button in the window's bar scrolls with nothing.
                let scroll = entry.source.flatMap { (entry.run != nil || (presenter.toolbar.anchor(of: $0, in: entry.layer) == nil && !presenter.statusItems.places($0))) ? presenter.anchorScroll($0, outside: entry.layer) : nil } ?? .zero
                let at = presenter.placePainted(entry.popover, laid: box.size, anchor: anchor, scroll: scroll,
                                                pageScroll: document == nil ? .zero : presenter.viewport.contentView.bounds.origin, overflow: PositionArea.overflow(of: entry.popover, page: page),
                                                history: &entry.placement, told: &entry.block, in: entry.layer, bounds: entry.layer.bounds)
                box = NSRect(origin: at.origin, size: at.size)
            } else if let at = presenter.placeAtInset(entry.popover, laid: box.size, told: &entry.block, in: entry.layer, bounds: entry.layer.bounds) {
                box.origin = at.origin
            } else {
                // One opened with no invoker sits in the middle, sized in the viewport its top layer implies.
                box.origin = NSPoint(x: (entry.layer.bounds.width - box.width) / 2, y: (entry.layer.bounds.height - box.height) / 2)
            }
            if entry.popover.frame != box { entry.popover.frame = box }
        }
    }

    func restore(_ entry: Entry) {
        let pop = entry.popover
        pop.removeFromSuperview()
        entry.layer.removeFromSuperview()
        if live(pop), let parent = entry.parent {
            let siblings = parent.subviews
            if entry.index < siblings.count { parent.addSubview(pop, positioned: .below, relativeTo: siblings[entry.index]) }
            else { parent.addSubview(pop) }
            pop.frame = entry.frame
        }
        pop.updateMaterial()
    }

    /// A style change moves the same open subtree between presentations.
    func syncPresentation(_ entry: Entry) {
        let pop = entry.popover, hasFallbacks = pop.style["position_try_fallbacks"] != nil
        let hasAnchorCard = pop.usesAnchorCard
        guard entry.hasFallbacks != hasFallbacks || entry.hasAnchorCard != hasAnchorCard else { return }
        entry.hasFallbacks = hasFallbacks
        entry.hasAnchorCard = hasAnchorCard
        if entry.menu == nil { entry.anchorFlip = hasAnchorCard ? (entry.anchorFlip ?? false) : nil }
        let wantNative = wantsWindow(pop) && !entry.keepsPainted && !rendersNothing(pop, in: entry.stack)
            && !aboveModal.contains { $0.kind == .hint && $0.order > entry.order }
            && entry.order >= (presenter?.dialogs.modalOrder ?? 0)
        guard wantNative != (entry.native != nil) else { return }
        movePresentation(entry)
    }

    /// AppKit's popover of `entry` painted in its place for good, under a hint (`MenuHost.paintNative`).
    func paintInPlace(_ entry: Entry) {
        assert(entry.native != nil, "only AppKit's popover is painted in its place")
        entry.keepsPainted = true
        movePresentation(entry)
    }

    /// Moves `entry`'s open subtree to AppKit's popover or out of it, keeping its focus: it neither toggles the
    /// popover nor gives it a new presentation identity.
    private func movePresentation(_ entry: Entry) {
        let pop = entry.popover
        guard entry.menu == nil, let presenter, presenter.viewport.window != nil else { return }
        let oldWindow = pop.window
        let focused = oldWindow.flatMap(focusOwner)
        let selection = (oldWindow?.firstResponder as? NSTextView)?.selectedRange()
        let wasKey = oldWindow?.isKeyWindow == true
        if let native = entry.native {
            // Closing only the container must not close the logical popover,
            // and no outgoing animation may later take its subtree back.
            entry.native = nil
            dismiss(native, immediately: true)
            // Dismissing the native window can blur a control whose handler closes or reopens `pop`.
            guard entries.contains(where: { $0 === entry }), entry.native == nil, entry.menu == nil,
                  let window = paintWindow(pop, from: entry.source) else { return }
            paint(entry, in: window)
        } else {
            guard let source = entry.source, let window = source.window else { return }
            // BlockHost must record the authored parent as the subtree's home.
            restore(entry)
            guard entries.contains(where: { $0 === entry }), entry.native == nil, entry.menu == nil else { return }
            if !present(entry, from: source, in: window) {
                guard entries.contains(where: { $0 === entry }), entry.native == nil, entry.menu == nil,
                      let targetWindow = paintWindow(pop, from: entry.source) else { return }
                paint(entry, in: targetWindow)
            } else {
                guard entries.contains(where: { $0 === entry }), entry.native != nil else { return }
            }
        }
        layout()
        refresh()
        if entries.contains(where: { $0 === entry }), let focused, !focused.isHiddenOrHasHiddenAncestor,
           presenter.dialogs.blocks(focused) != true, let destination = focused.window {
            if wasKey { destination.makeKey() }
            destination.makeFirstResponder(focused)
            if let selection, let editor = destination.firstResponder as? NSTextView { editor.setSelectedRange(selection) }
        }
    }

    /// The toolbar-item API chooses its own edge and has no gap parameter.
    static func usesToolbarAnchor(_ pop: NodeView) -> Bool {
        pop.style["position_area"] == nil && PositionArea.margins(of: pop) == .init()
    }

    /// Whether `window` is one of this session's popovers'.
    func hosts(_ window: NSWindow) -> Bool {
        entries.contains { $0.native?.window === window } || leaving.contains { $0.window === window }
    }
    /// Hold popovers below the front modal open without mouse input until exposed again.
    func syncModalWindows() {
        let modal = presenter?.dialogs.modalOrder ?? 0
        for entry in entries { syncModalWindow(entry, belowModal: entry.order < modal) }
    }

    private func syncModalWindow(_ entry: Entry, belowModal: Bool) {
        guard let native = entry.native else { return }
        assert(entry.kind != .hint, "a hint is never presented as an NSPopover")
        // AppKit auto-closes a `.transient` popover when its host window attaches or ends a sheet.
        let underAlert = presenter?.alerts.holdsPopoverBelow(entry.order) == true
        let behavior: NSPopover.Behavior = belowModal || underAlert || entry.kind == .manual ? .applicationDefined : .transient
        if native.popover.behavior != behavior { native.popover.behavior = behavior }
        // Pass clicks through to the window behind the popover so it cannot take the key window from the sheet.
        native.window?.ignoresMouseEvents = belowModal
    }

    /// The popovers AppKit shows, each a Tab loop of its own (KeyViewLoopMac.swift).
    var windowed: [NativePopover] { entries.compactMap(\.native) }
    func repointWindowed() { for entry in entries { entry.native?.repoint() } }

    /// Show `entry`'s popover as AppKit's, against `source`. False when
    /// there is nothing to anchor it to: it is painted then.
    func present(_ entry: Entry, from source: NodeView, in window: NSWindow) -> Bool {
        guard let presenter else { return false }
        let pop = entry.popover
        // At its authored `left`/`top` (LLP 1021 D2): a 1×1 rectangle at that
        // point of the viewport, as a hand-built app points a popover at a
        // click, read again as the insets change while it shows (`repoint`).
        // It is the window's, as the CSS box is the viewport's: not the
        // invoker's, which the point may lie outside of or scroll away from.
        let windowContent = window.contentView
        let pressed = { [weak presenter, weak pop, weak windowContent] () -> NSRect? in
            guard let presenter, let pop, let windowContent, let at = PositionArea.inset(of: pop, viewport: presenter.clientSize) else { return nil }
            return NSRect(origin: presenter.point(fromClient: at, in: windowContent), size: CGSize(width: 1, height: 1))
        }
        // A button in the window's bar has no box in the page: its item's.
        // AppKit shows no popover against an anchor it cannot see (measured:
        // a window not on screen, a hidden view, one scrolled out of sight).
        let view: NSView, invoker: NSRect
        if let windowContent, pressed() != nil, source.window != nil {
            (view, invoker) = (windowContent, windowContent.convert(self.anchor(source, in: source, run: entry.run), from: source))
        } else if entry.run == nil, let content = windowContent, let bar = presenter.toolbar.anchor(of: source, in: content) { (view, invoker) = (content, bar) }
        else if entry.run == nil, let status = presenter.statusItems.button(for: source), status.window?.isVisible == true, status.window!.frame.height > 0 {
            (view, invoker) = (status, status.bounds)
        } else if entry.run == nil, let content = windowContent, let status = presenter.statusItems.anchor(of: source, in: content) {
            (view, invoker) = (content, status)
        } else if source.window != nil, entry.run != nil || !presenter.statusItems.places(source) { (view, invoker) = (source, self.anchor(source, in: source, run: entry.run)) }
        else { return false }
        guard view.window?.isVisible == true else { return false }
        // Pointed at in `view`: one opened at its invoker and given insets
        // later points at them from the invoker's coordinates.
        let pointed = { [weak view, weak windowContent] () -> NSRect? in
            guard let view, let rect = pressed() else { return nil }
            if view === windowContent { return rect }
            guard let sourceWindow = windowContent?.window, let targetWindow = view.window else { return nil }
            if sourceWindow === targetWindow { return view.convert(rect, from: windowContent) }
            let screen = sourceWindow.convertToScreen(windowContent!.convert(rect, to: nil))
            return view.convert(targetWindow.convertFromScreen(screen), from: nil)
        }
        let anchor = pointed() ?? invoker
        let native = NativePopover(host: self, node: pop, home: entry.frame)
        entry.native = native
        // AppKit's popover gives its own block and takes it back on its
        // finish: a region told before is told again if it is painted again,
        // and one not yet told is not told over AppKit's.
        entry.block = nil
        presenter.regionsUntold.removeValue(forKey: pop.id)
        syncModalWindow(entry, belowModal: entry.order < presenter.dialogs.modalOrder)
        native.popover.animates = !ExactEnv.agentFreezes
        native.content.pointerTracking = { [weak presenter] in presenter?.trackPointer($0) }
        // As large as its content, at most what the screen can show beside AppKit's own margin.
        // A block's used size holds the box's margins, which are no part of the popover.
        let screen = (view.window?.screen ?? window.screen ?? NSScreen.main)?.visibleFrame.size ?? window.frame.size
        let maximum = CGSize(width: max(1, screen.width - 2 * Self.popoverMargin), height: max(1, screen.height - 2 * Self.popoverMargin))
        let margins = PositionArea.margins(of: pop), edge = Self.edge(PositionArea.of(pop))
        presenter.blocks.show(pop, in: native.content, block: .atMost(maximum), owner: false) { [weak native, weak pop] size in
            // Its margins as they are now: a change while open resizes it too.
            let margins = pop.map(PositionArea.margins(of:)) ?? margins
            native?.fit(CGSize(width: size.width - margins.left - margins.right, height: size.height - margins.top - margins.bottom))
            native?.reanchor(margins)
        }
        // A presenter with no session lays nothing out again: the popover keeps the page's box.
        if presenter.blocks.used[pop.id] == nil { pop.setFrameOrigin(.zero) }
        pop.isHidden = false
        // The author's margin stands between the popover and its invoker: the
        // anchor's rectangle moved out by it, in the window's content view,
        // since AppKit keeps a rectangle to the view it is given in.
        // A margin or `position-area` changed while shown updates the rect or
        // re-shows against the new edge or toolbar item.
        native.resolveAnchor = { [weak presenter, weak pop, weak source, weak window, weak view] (margins: PositionArea.Margins, edge: NSRectEdge) -> NativePopover.Anchor? in
            guard let pop else { return nil }
            if let presenter, let source, let window,
               Self.usesToolbarAnchor(pop), pointed() == nil,
               let item = presenter.toolbar.items[source.id],
               window.toolbar?.items.contains(where: { $0 === item }) == true {
                return .toolbar(item)
            }
            guard let view, view.window?.isVisible == true else { return nil }
            let content = view.isFlipped ? view.window?.contentView : nil
            let at: NSView = margins.gap(edge) > 0 ? content ?? view : view
            let gap = view.isFlipped ? margins.gap(edge) : 0
            var rect = pointed() ?? invoker
            switch edge {
            case .minY: rect.origin.y -= gap; rect.size.height += gap
            case .maxY: rect.size.height += gap
            case .maxX: rect.size.width += gap
            default: rect.origin.x -= gap; rect.size.width += gap
            }
            let targetRect = at === view ? rect : at.convert(rect, from: view)
            return .view(at, targetRect, at.isFlipped ? edge : Self.unflipped(edge))
        }
        native.applyAnchor(margins: margins, edge: edge, initial: true)
        guard native.popover.isShown else {
            // AppKit showed none (its invoker is hidden or scrolled out of
            // sight): the page paints it, as it would have. Its subtree goes
            // home first, and is no open popover while it does: the batch
            // that takes its block back would show it in the page and count
            // its text twice.
            entry.native = nil
            pop.isHidden = true
            native.popover.close()
            apart(entry) { native.finish() }
            return false
        }
        // The Tab loop in it is this session's, never AppKit's geometric one.
        native.window?.autorecalculatesKeyViewLoop = false
        syncModalWindow(entry, belowModal: entry.order < presenter.dialogs.modalOrder)
        presenter.syncKeyViewLoop()
        // AppKit puts the caret in its first field; an `autofocus` the author wrote wins.
        if let target = presenter.carrying("autofocus").first(where: {
            contains(pop, $0) && $0.props["autofocus"] == "true" && !$0.inert && !$0.disabled && !$0.isHiddenOrHasHiddenAncestor
        }) { native.window?.makeFirstResponder(presenter.keyView(of: target)) }
        return true
    }
    /// What AppKit leaves around a popover's content, a side (measured).
    static let popoverMargin: CGFloat = 13
    /// The edge of the invoker a `position-area` names, in a flipped view
    /// (a node's): `top` above it, `right` beside it, anything else below.
    static func edge(_ area: String) -> NSRectEdge {
        area.hasPrefix("top") ? .minY : area.hasPrefix("right") ? .maxX : area.hasPrefix("left") ? .minX : .maxY
    }
    private static func unflipped(_ edge: NSRectEdge) -> NSRectEdge { edge == .minY ? .maxY : edge == .maxY ? .minY : edge }

    /// This host closes `native`: the page's rules did, or its own buttons.
    /// AppKit animates it away and says when it has gone (`closed`); one
    /// that is not shown, or shown with no animation, has gone already.
    /// `immediately`: with no animation, so its subtree is home when this returns.
    func dismiss(_ native: NativePopover, immediately: Bool = false) {
        guard !native.finished else { return }
        presenter?.clearHover(in: native.content.window)
        if !leaving.contains(where: { $0 === native }) { leaving.append(native) }
        if immediately { native.popover.animates = false }
        if native.popover.isShown { native.popover.close() }
        if !native.popover.isShown || !native.popover.animates { native.finish() }
    }
    /// Record when AppKit's transient close was triggered by a click on
    /// `native`'s own invoker, so the matching mouse-up toggle leaves it closed
    /// even when the close animates and `popoverDidClose` fires after a later event.
    func willClose(_ native: NativePopover) {
        guard let entry = entries.first(where: { $0.native === native }),
              let event = NSApp.currentEvent, [.leftMouseDown, .leftMouseUp].contains(event.type),
              let source = entry.source,
              let hit = event.window?.contentView?.superview?.hitTest(event.locationInWindow),
              contains(source, hit)
                  || presenter?.statusItems.button(for: source).map({ contains($0, hit) }) == true
                  || presenter?.toolbar.hits(source, view: hit, at: event.locationInWindow) == true
        else { return }
        dismissedByClick = (ObjectIdentifier(source), event.eventNumber)
    }
    /// AppKit says `native` has gone. Closed by AppKit itself (a click
    /// elsewhere, another window, the app left), the page's popover closes
    /// with it; any invoker click was already captured in `willClose(_:)` so
    /// a fresh click arriving before `popoverDidClose` is never suppressed.
    func closed(_ native: NativePopover) {
        if let entry = entries.first(where: { $0.native === native }) {
            close(entry.popover, restoreFocus: false)
        }
        native.finish()
        if !entries.isEmpty { layout() }
    }
    /// Whether the click being handled is the one with which AppKit closed
    /// `source`'s popover: its press toggles nothing open again.
    func closedByThisClick(_ source: NodeView) -> Bool {
        guard let mark = dismissedByClick, mark.source == ObjectIdentifier(source), let event = NSApp.currentEvent,
              [.leftMouseDown, .leftMouseUp].contains(event.type), event.eventNumber == mark.click else { return false }
        return true
    }
}

extension NodeView {
    /// The corner of AppKit's menu panel under a menu this host paints: the
    /// driver's (LLP 1021 D4), and a person's where no `NSMenu` shows it.
    /// An `NSMenu`'s window holds an `NSGlassEffectView`, `.regular`, with
    /// this corner (the metrics' `menu-radius`, sent as
    /// `defaultSurfaceRadius`), and without it an unstyled menu is bare rows
    /// over the page. Nil where its author wrote a surface in any state,
    /// which is then the menu's (the compiler's `defaultSurface` says so, as
    /// for any popover), and where it is not painted.
    var paintedMenuRadius: CGFloat? {
        guard superview is PopoverLayer, props["popover"] != nil, props["accessibilityRole"] == "menu",
              props["defaultSurface"] == "true", backdropOperations.isEmpty,
              let radius = props["defaultSurfaceRadius"].flatMap(Double.init) else { return nil }
        return CGFloat(radius)
    }
}

/// Transparent space passes through, so light dismiss never swallows the
/// outside click or makes the rest of the page modal.
final class PopoverLayer: NSView {
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = raisedHit(super.hitTest(point), point)
        return hit === self ? nil : hit
    }
    // A hit inside a popover may forward through plain views, but never
    // beyond the top layer to the page's responder chain.
    override func mouseDown(with event: NSEvent) {}
    override func mouseDragged(with event: NSEvent) {}
    override func mouseUp(with event: NSEvent) {}
    override func rightMouseDown(with event: NSEvent) {}
    override func rightMouseDragged(with event: NSEvent) {}
    override func rightMouseUp(with event: NSEvent) {}
    override func otherMouseDown(with event: NSEvent) {}
    override func otherMouseDragged(with event: NSEvent) {}
    override func otherMouseUp(with event: NSEvent) {}
}
#endif
