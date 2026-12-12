#if os(macOS)
import AppKit

/// HTML's top layer belongs to the session, not to NSApp or a second runner.
/// The actual subtree moves; fields, selection and app state remain the same.
/// A `dialog` that is no alert is AppKit's sheet on its window, holding that
/// subtree (LLP 1115.002 D7.2, SheetsMac.swift); under the driver's own
/// chrome it is painted in the page over a backdrop, as it was. A modal route
/// is a sheet by the same means (D7.4, RouteSheetMac.swift): an entry here
/// whose node is the route, which navigation shows and takes away.
/// A popover that holds a modal dialog stays open and inert beneath it.
package final class DialogHost {
    private(set) package weak var presenter: Presenter?
    package final class Entry {
        package var dialog: NodeView
        /// Its authored parent: the container of the node it was lifted out
        /// of, as that node has it now (`MenuHost.Entry.parent`).
        var parent: NSView? { home?.container ?? held }
        private weak var home: NodeView?
        private weak var held: NSView?
        weak var previous: NSView?
        /// The native popover's window that was key as it opened, which is key again when it closes.
        weak var keyPopover: NSWindow?
        var index: Int
        /// This presentation's rank among dialogs, alerts and popovers.
        var order = 0
        let selection: NSRange?
        package var frame: NSRect
        let backdrop = DialogBackdrop(frame: .zero)
        /// Its sheet, while AppKit presents it; nil while it is painted.
        package var sheet: DialogSheet?
        /// Closed, with its sheet still to leave in its turn among AppKit's sheet calls (LLP 1115.002 D7.5).
        package var leaving = false
        /// A batch closed it, taking its node or its place: its app hears no `close`.
        var silent = false
        /// A modal route in its sheet, not a `dialog`: what its sheet shows
        /// of its header, and the header's nodes hidden while it does.
        package let route: Bool
        package var routeBase: NodeView?
        package var header: (any SheetHeading)?
        package var stoodFor: [NodeView] = []
        package init(_ dialog: NodeView, previous: NSView?, route: Bool = false) {
            self.dialog = dialog; self.previous = previous; self.route = route
            selection = ((previous as? NSTextField)?.currentEditor() as? NSTextView)?.selectedRange()
                ?? (previous as? NSTextView)?.selectedRange()
            held = dialog.superview
            if let node = dialog.nodeSuperview, node.container === held { home = node }
            index = held?.subviews.firstIndex(of: dialog) ?? 0
            frame = dialog.frame
        }
    }
    private(set) package var entries: [Entry] = []
    /// A view a list renewed for another item (LLP 1078, RenewMac.swift) is
    /// no place to give the focus back to, as a destroyed one is not.
    func renewed(_ view: NodeView) {
        for entry in entries where entry.previous?.belongs(to: view) == true { entry.previous = nil }
    }
    /// The last rank issued in this session's top layer.
    private var topLayerOrder = 0
    /// Every host takes its rank here when a presentation opens.
    func nextTopLayerOrder() -> Int {
        topLayerOrder += 1
        return topLayerOrder
    }
    /// The rank below which the top layer is inert, or zero with no modal.
    var modalOrder: Int {
        let alert = presenter?.alerts.presented
        return max(alert?.popover == false ? alert?.order ?? 0 : 0, entries.last?.order ?? 0)
    }
    /// Painted in the page, not AppKit's sheet: the driver's own chrome
    /// (`--chrome agent`), as it paints the header and the tablist. A test
    /// of the painted presentation says so.
    package var painted = ExactEnv.authoredChrome
    /// A mouse went down on the window behind a sheet (SheetsMac.swift).
    var downBehind = false
    /// The routes' sheets are being reconciled, and a batch asked again meanwhile (RouteSheetMac.swift).
    package var routeSync = (running: false, again: false)
    /// A modal route waits for the session to be idle to arrive in its sheet (`syncRoutes`).
    package var routeArrivalPending = false
    /// A sheet is being made: the reports that makes are answered before `prepare` returns (`postsViewReports`).
    var preparingSheet = false
    /// What waits for the session to be idle, in the order asked: a sheet to open (`sheet`), or what an action
    /// asked after one.
    private final class Arrival {
        let work: () -> Void
        let sheet: Bool
        /// A wait for the session to be idle is asked for it.
        var waits = false
        init(_ work: @escaping () -> Void, sheet: Bool) {
            self.work = work
            self.sheet = sheet
        }
    }
    private var arrivals: [Arrival] = []
    /// The head of `arrivals`, while its work runs, and how many it has put behind itself.
    private weak var running: Arrival?
    private var asked = 0
    private var accessibilityBlocker: ObjectIdentifier?
    /// The native button drawn as the open dialog's default (DefaultButtonMac.swift).
    weak var drawnDefault: NativeButtonMac?
    package var active: NodeView? { entries.last?.dialog }
    /// LLP 1080.001 D3: an open dialog's backdrop; the dialogs it lifts.
    func inspectionOwns(_ view: NSView) -> Bool { entries.contains { $0.backdrop === view } }
    func projects(_ node: NodeView) -> Bool { entries.contains { $0.dialog === node } }
    var presented: [NodeView] { entries.map(\.dialog) }
    /// A painted backdrop accepts clicks independently of its dialog's CSS.
    /// AppKit's sheets have no authored backdrop hit in the page window.
    var backdrop: TopLayerBackdrop? {
        guard let presenter, let entry = entries.last, entry.sheet == nil,
              entry.backdrop.window != nil, !entry.backdrop.isHiddenOrHasHiddenAncestor else { return nil }
        let clip = presenter.viewport.contentView
        let rect = clip.convertNativePresentation(entry.backdrop.visibleRect, from: entry.backdrop)
        return (entry.dialog.id, rect.offsetBy(dx: -clip.bounds.minX, dy: -clip.bounds.minY), nil)
    }
    package init(_ presenter: Presenter) { self.presenter = presenter }

    package func owns(_ node: NodeView) -> Bool { entries.contains { $0.dialog === node } }
    /// Open as its app sees it: in the top layer, and not on its way out of it.
    func isOpen(_ dialog: NodeView) -> Bool { entries.contains { $0.dialog === dialog && !$0.leaving } }
    /// A sheet stands over the modal segment whose first route is `base`.
    package func hasSheet(over base: NodeView) -> Bool { entries.contains { $0.route && $0.routeBase === base } }
    /// A presented dialog's authored parent, painted over its backdrop or in
    /// its sheet; nil for any other node. A modal route's is navigation's.
    func authoredParent(of node: NodeView) -> NSView? { entries.first { $0.dialog === node && !$0.route }?.parent }
    func isBehindModal(_ source: NSView) -> Bool {
        guard let active else { return false }
        return presenter?.menus.contains(active, source) != true
    }
    func blocks(_ node: NSView) -> Bool {
        guard let active else { return false }
        // An alert over the dialog is the top modal: its rows are its own.
        if let alert = presenter?.alerts.modal, presenter?.menus.contains(alert, node) == true { return false }
        // A route's sheet's own rows are the sheet's, as the route in it is.
        if entries.last?.sheet?.chrome?.owns(node) == true { return false }
        return presenter?.menus.contains(active, node) != true
    }
    private var accessibleActive: NodeView? {
        guard let active, active.accessibilityVisible, !active.accessibilityHiddenByProp else { return nil }
        return active
    }
    func accessibilityBlocks(_ node: NSView) -> Bool {
        guard let active = accessibleActive else { return false }
        return presenter?.menus.contains(active, node) != true
    }
    package func live(_ node: NodeView) -> Bool { presenter?.views[node.id] === node }
    /// The window the open dialog is in: its sheet's, or the page's.
    package var window: NSWindow? { active?.window ?? presenter?.viewport.window }
    package func focusOwner(_ window: NSWindow) -> NSView? {
        guard let view = window.firstResponder as? NSView else { return nil }
        if let editor = view as? NSTextView, editor.isFieldEditor {
            return editor.delegate as? NSView ?? editor
        }
        return view
    }
    /// What activating `source` does to a dialog once its own handler has
    /// run: the surviving button's invocation then (`Invocation`).
    func command(_ source: NodeView, fromNativeMenu: Bool = false, bubbled: Bool = false) -> (() -> Void)? {
        guard !source.disabled, !(bubbled ? source.authoredInert : source.inert), (fromNativeMenu || !source.isHiddenOrHasHiddenAncestor || presenter?.toolbar.contains(source) == true),
              source.isButton, dialogInvocation(source) != nil || source.handlers.contains("press") else { return nil }
        return { [weak self, weak source] in
            guard let self, let source else { return }
            let bubbled = bubbled && self.isBehindModal(source)
            guard self.live(source), !source.disabled, !(bubbled ? source.authoredInert : source.inert),
                  let invocation = self.dialogInvocation(source), self.live(invocation.target),
                  !bubbled || !invocation.target.inert else { return }
            if invocation.action == .showModal { self.show(invocation.target) }
            // HTML's `close` does nothing to a dialog showing as a popover.
            else if self.presenter?.menus.showsAsPopover(invocation.target) == false {
                self.afterArrivals { [weak self, weak target = invocation.target] in
                    if let target { self?.close(target) }
                }
            }
        }
    }
    private func dialogInvocation(_ source: NodeView) -> Invocation? {
        guard let invocation = presenter?.invocation(of: source),
              invocation.action == .showModal || invocation.action == .close else { return nil }
        return invocation
    }
    /// @ref LLP 1115.002 D7.5 — `showModal()`. The dialog is in no sheet, and the page is as it was, until the
    /// session is idle: its sheet is then made, sized by the layout that answers in that turn, and begun.
    func show(_ dialog: NodeView) {
        if painted { return showNow(dialog) }
        arrive { [weak self, weak dialog] in
            if let dialog { self?.showNow(dialog) }
        }
    }

    /// What the running work asks for goes behind it, ahead of what was asked before it ran: a second
    /// `showModal`, and what the same action asks after that.
    private func queue(_ item: Arrival) {
        if let running, arrivals.first === running, SheetTransitions.isBetweenAnimations {
            arrivals.insert(item, at: min(1 + asked, arrivals.count))
            asked += 1
        } else { arrivals.append(item) }
    }

    /// `work` opens a sheet: it runs when the session is idle, in its turn among every session's sheets.
    package func arrive(_ work: @escaping () -> Void) {
        let item = Arrival(work, sheet: true)
        queue(item)
        admit(item)
    }

    /// `work` now, or after the sheets that wait to arrive: what an action asks after its `showModal`
    /// (a `focus`, a popover, a `close`) finds the sheet up. What such work asks in its own turn runs with it,
    /// unless it has asked for a sheet first.
    package func afterArrivals(_ work: @escaping () -> Void) {
        let inItsTurn = running.map { !$0.sheet } == true && asked == 0 && SheetTransitions.isBetweenAnimations
        if arrivals.isEmpty || inItsTurn { work() }
        else if running?.sheet == false { queue(Arrival(work, sheet: false)) }
        else { arrivals.append(Arrival(work, sheet: false)) }
    }

    /// `sheet`'s turn among AppKit's sheet calls, taken when it is asked for. It runs there if it is the head of
    /// what waits and the session is idle, and what an action asked after it follows; a slice or a cover report
    /// in flight is waited for, and the turn asked for again.
    private func admit(_ sheet: Arrival) {
        SheetTransitions.run { [weak self, weak sheet] in
            guard let self, let sheet, arrivals.first === sheet else { return }
            if let session = presenter?.session, !session.isIdle {
                guard !sheet.waits else { return }
                sheet.waits = true
                return session.whenIdle(bound: true) { [weak self, weak session, weak sheet] in
                    session?.afterApplying { [weak self, weak sheet] in
                        sheet?.waits = false
                        if let sheet { self?.admit(sheet) }
                    }
                } cancelled: { [weak self, weak sheet] in
                    if let sheet, self?.arrivals.first === sheet { self?.dropArrivals() }
                }
            }
            while let item = arrivals.first, item === sheet || !item.sheet {
                // It stays the head while it runs, so what is asked during its sheet's arrival waits behind it;
                // a reset in that time empties the queue.
                (running, asked) = (item, 0)
                item.work()
                running = nil
                guard arrivals.first === item else { return }
                arrivals.removeFirst()
            }
            // The next sheet has its own turn, which came while one before it waited: asked for again.
            if let next = arrivals.first { admit(next) }
        }
    }

    private func dropArrivals() {
        arrivals.removeAll()
        routeArrivalPending = false
    }

    private func showNow(_ dialog: NodeView) {
        guard let presenter, !owns(dialog), live(dialog), let window = presenter.viewport.window,
              !presenter.menus.showsAsPopover(dialog), let parent = dialog.superview, presenter.menus.connected(parent) else { return }
        // A confirmation in the alert shape is the platform's alert, a sheet
        // on the window (LLP 1115.000 D7.6, AlertsMac.swift). HTML: showModal
        // on an open modal dialog does nothing.
        if presenter.alerts.isOpen(dialog) || presenter.alerts.present(dialog, from: nil, popover: false) { return }
        // Over the dialog that is open, when one is: its sheet's window.
        let front = self.window ?? window
        present(Entry(dialog, previous: focusBeforePresentation(over: front)), over: front)
    }

    /// What holds the keyboard as a dialog opens: a native popover's window has its own first responder
    /// (`Presenter.focusResponder`), which the sheet's window takes the keyboard from.
    private func focusBeforePresentation(over front: NSWindow) -> NSView? {
        ((presenter?.menus.focusWindows ?? []) + [front]).lazy.compactMap { self.focusOwner($0) }.first
    }

    /// `entry` joins the top layer: a dialog painted or in its sheet, a
    /// modal route in its sheet.
    /// `wanted`: asked once the sheet is laid out, since that layout can land a batch that takes a route away again;
    /// a sheet no longer wanted goes back unseen.
    package func present(_ entry: Entry, over front: NSWindow, wanted: () -> Bool = { true }) {
        guard let presenter else { return }
        let dialog = entry.dialog
        presenter.menus.closeOutside(dialog)
        guard entry.route || (live(dialog) && entry.parent.map(presenter.menus.connected) == true && !owns(dialog)) else { return }
        entry.keyPopover = presenter.menus.focusWindows.first(where: \.isKeyWindow)
        entry.order = nextTopLayerOrder()
        entries.append(entry)
        presenter.menus.modalChanged()
        if painted, !entry.route {
            entry.backdrop.host = self
            entry.backdrop.dialog = dialog
            entry.backdrop.autoresizingMask = [.width, .height]
            presenter.viewport.addSubview(entry.backdrop)
            entry.backdrop.setPaintForeground()
            entry.backdrop.addSubview(dialog)
        } else { prepare(entry, over: front) }
        // The layout that sized it can land a batch that closes it: it is then never begun.
        guard entries.contains(where: { $0 === entry }), !entry.leaving else { return }
        guard wanted() else { return closeNow(dialog, restoreFocus: false, notify: false) }
        dialog.isHidden = false
        layout()
        presenter.mouseSwipe.cancel(); presenter.mouseDrags.height.cancel()
        presenter.mouseDrags.transform.cancel(); presenter.reorders.mouse.cancel()
        presenter.mouseLayoutPan.abandon(); presenter.selection.clear()
        presenter.session?.canvases.cancelMovedControls()
        refreshInputGates()
        presenter.syncKeyViewLoop()
        syncDefaultButton()
        presenter.syncAccessibility()
        presenter.shortcuts.sync()
        // The focus is in the sheet before it shows: it arrives with it.
        enterFocus()
        // AppKit brings the sheet in before `begin` returns, and the main
        // queue turns meanwhile: the dialog may have closed in it. A default
        // button arrives without its key equivalent (`DefaultButtonSheetMacTests`
        // holds that it has one), so it is given again.
        if entry.sheet != nil, begin(entry) { syncDefaultButton() }
    }
    /// A dialog in its sheet closes in its turn among AppKit's sheet calls (`SheetTransitions`): at once, unless a
    /// batch is being applied or another sheet is arriving or leaving.
    package func close(_ dialog: NodeView, restoreFocus: Bool = true, notify: Bool = true) {
        if presenter?.alerts.close(dialog, notify: notify) == true { return }
        guard let entry = entries.first(where: { $0.dialog === dialog }) else { return }
        if entry.sheet == nil { return closeNow(dialog, restoreFocus: restoreFocus, notify: notify) }
        entry.leaving = true
        if !notify { entry.silent = true }
        SheetTransitions.perform { [weak self, weak entry] in
            guard let self, let entry, entries.contains(where: { $0 === entry }) else { return }
            closeNow(entry.dialog, restoreFocus: restoreFocus, notify: notify && !entry.silent)
        }
    }

    func closeNow(_ dialog: NodeView, restoreFocus: Bool, notify: Bool) {
        guard entries.contains(where: { $0.dialog === dialog }) else { return }
        presenter?.mouseChain.bubbledPress?.cancel(in: dialog)
        // What stands on its sheet leaves first: an alert, a dialog opened over it.
        clear(above: dialog)
        guard entries.contains(where: { $0.dialog === dialog }) else { return }
        for popover in presenter?.menus.presented ?? [] where presenter?.menus.contains(dialog, popover) == true {
            presenter?.menus.close(popover, restoreFocus: false)
        }
        // Closing a nested popover can run blur handlers that mutate `entries`.
        guard let i = entries.firstIndex(where: { $0.dialog === dialog }) else { return }
        // The window the focus goes back to: the page's, or the one a sheet stood on.
        let window = entries[i].sheet?.over ?? presenter?.viewport.window
        let hadFocus = window.map { ownsFocus($0) } ?? false
        let entry = entries[i]
        let key = entry.sheet?.window.isKeyWindow == true
        // Its sheet leaves with the dialog still in it, as a person watches it go.
        if let sheet = entry.sheet {
            entry.leaving = true
            end(sheet)
        }
        guard let at = entries.firstIndex(where: { $0 === entry }) else { return }
        entries.remove(at: at)
        let wasTop = at == entries.count
        if let sheet = entry.sheet { release(entry, from: sheet) }
        // A route is shown and hidden by navigation.
        if !entry.route { dialog.isHidden = true }
        if entry.sheet == nil {
            dialog.removeFromSuperview()
            entry.backdrop.removeFromSuperview()
            if live(dialog), let parent = entry.parent {
                let siblings = parent.subviews
                if entry.index < siblings.count { parent.addSubview(dialog, positioned: .below, relativeTo: siblings[entry.index]) }
                else { parent.addSubview(dialog) }
                dialog.frame = entry.frame
            }
        }
        refreshInputGates()
        presenter?.syncKeyViewLoop()
        syncDefaultButton()
        // What held the focus when it opened takes it back: the page under
        // a sheet gave it up as its nodes became inert, as under a painted one.
        var destination = window
        let popoverWindows = presenter?.menus.focusWindows ?? []
        if wasTop, restoreFocus, hadFocus, let window {
            if let previous = entry.previous, let owner = previous.window,
               owner === window || popoverWindows.contains(where: { $0 === owner }),
               !previous.isHiddenOrHasHiddenAncestor, !blocks(previous),
               !((previous as? NodeView)?.inert ?? false) {
                owner.makeFirstResponder(previous)
                if let range = entry.selection, let editor = owner.firstResponder as? NSTextView { editor.setSelectedRange(range) }
                destination = owner
            } else if active != nil { enterFocus() }
            else { window.makeFirstResponder(presenter?.viewport) }
        }
        // AppKit makes the sheet's parent key as the sheet ends, and a transient popover closes when another
        // window becomes key: the popover's window is key again before it is transient again.
        if wasTop, restoreFocus, let popover = entry.keyPopover, popover.isVisible,
           popoverWindows.contains(where: { $0 === popover }), key || window?.isKeyWindow == true {
            popover.makeKey()
        } else if key, let destination, destination.isVisible { destination.makeKey() }
        presenter?.navigation.dialogDidClose()
        presenter?.menus.modalChanged()
        presenter?.syncAccessibility()
        presenter?.shortcuts.sync()
        if notify, !entry.route { dialog.queueDialogClose() }
        presenter?.afterBatch { [weak presenter] in presenter?.toolbar.sync() }
    }
    /// Everything presented goes, in its turn among AppKit's sheet calls: a sheet AppKit is bringing in cannot be
    /// ended until that call returns, and none is ended inside a batch.
    func reset() {
        dropArrivals()
        guard entries.contains(where: { $0.sheet != nil }) || presenter?.alerts.presented != nil else { return resetPresented() }
        // A sheet that must wait for its turn is closed from here and keeps what it shows: the reset goes on to
        // empty it.
        if SheetTransitions.defers {
            for entry in entries { (entry.leaving, entry.silent) = (true, true); entry.sheet?.freeze() }
        }
        SheetTransitions.perform { [weak self] in self?.resetPresented() }
    }

    private func resetPresented() {
        presenter?.alerts.reset()
        // A route's sheet is not brought back by the batch its leaving sends: navigation still names its route.
        let was = routeSync.running
        routeSync.running = true
        while let dialog = active { closeNow(dialog, restoreFocus: false, notify: false) }
        routeSync = (was, false)
        downBehind = false
        accessibilityBlocker = nil
        drawnDefault = nil
    }
    /// A children op still addresses the authored parent, even while a dialog
    /// is in the top layer. Removing that edge retires its presentation.
    func children(_ parent: NSView, _ wanted: [NodeView]) {
        // A leaving sheet still holds its dialog: where the batch puts the dialog is where it goes back to.
        for entry in entries where !entry.route && entry.leaving {
            moveSheetHome(entry, in: parent, wanted)
        }
        // A route's sheet leaves after the batch (`syncRoutes`), never inside it.
        for entry in entries where !entry.route && !entry.leaving {
            let index = wanted.firstIndex(where: { $0 === entry.dialog })
            if (entry.parent === parent) != (index != nil) {
                if entry.sheet != nil { moveSheetHome(entry, in: parent, wanted) }
                leave(entry)
            }
            else if let index { entry.index = index }
        }
    }

    /// `parent`'s children are now `wanted`: the place a dialog in its sheet returns to, when the sheet has gone.
    private func moveSheetHome(_ entry: Entry, in parent: NSView, _ wanted: [NodeView]) {
        guard let blocks = presenter?.blocks else { return }
        if let index = wanted.firstIndex(where: { $0 === entry.dialog }) {
            blocks.moveHome(of: entry.dialog, to: parent, after: wanted[..<index])
        } else if blocks.parent(of: entry.dialog) === parent {
            blocks.moveHome(of: entry.dialog, to: nil)
        }
    }

    /// A batch closed `entry`'s dialog. Its sheet ends once the batch has committed, over the whole page the
    /// batch left (LLP 1115.002 D7.5); one painted in the page goes at once.
    private func leave(_ entry: Entry) {
        if entry.sheet == nil { return close(entry.dialog, notify: false) }
        (entry.leaving, entry.silent) = (true, true)
        SheetTransitions.run { [weak self, weak entry] in
            guard let self, let entry, entries.contains(where: { $0 === entry }) else { return }
            close(entry.dialog, notify: false)
        }
    }
    package func frame(_ node: NodeView, _ frame: NSRect) -> Bool {
        guard let entry = entries.first(where: { $0.dialog === node }) else { return false }
        // In its sheet the frame is in the sheet's own space (its block's).
        if entry.sheet != nil { if node.frame != frame { node.frame = frame }; return true }
        entry.frame = frame
        layout()
        return true
    }
    func sync() {
        guard let presenter else { return }
        presenter.alerts.sync()
        for entry in entries where !entry.route && !entry.leaving {
            if !live(entry.dialog) || entry.dialog.props["semanticTag"] != "dialog"
                || entry.parent.map(presenter.menus.connected) != true || presenter.viewport.window == nil {
                leave(entry)
            }
        }
        // A `::backdrop` colour that changed while it is open, and the header its sheet's rows show.
        for entry in entries where !entry.route && !entry.leaving {
            if let sheet = entry.sheet, sheet.chrome != nil { presenter.navigation.syncDialogSheet(entry) }
            if let sheet = entry.sheet, sheet.begun {
                sheet.paintDim(entry.dialog.backdropColor, filter: entry.dialog.backdropPartOperations, shown: true)
            } else {
                entry.backdrop.needsDisplay = true
                entry.backdrop.filterBackdrop(entry.dialog.backdropPartOperations)
            }
        }
        var changed = false
        for dialog in presenter.carrying("tag:dialog") where dialog.props["popover"] == nil {
            let hidden = !owns(dialog) || dialog.style["display"]?.string == "none"
            if dialog.isHidden != hidden { dialog.isHidden = hidden; changed = true }
        }
        if changed || accessibleActive.map(ObjectIdentifier.init) != accessibilityBlocker { refreshInputGates() }
        layout()
        if active != nil || drawnDefault != nil { syncDefaultButton() }
        if let window, active != nil,
           ownsFocus(window), focusOwner(window).map({ blocks($0) }) ?? true { enterFocus() }
    }
    package func refreshInputGates() {
        guard let presenter else { return }
        accessibilityBlocker = accessibleActive.map(ObjectIdentifier.init)
        presenter.inputGates.refresh(Array(presenter.views.values))
        presenter.topLayerChanged()
    }
    func layout() {
        guard let presenter else { return }
        fitSheets()
        for entry in entries where entry.sheet == nil {
            entry.backdrop.frame = presenter.viewport.bounds
            presenter.zoomOverPage(entry.backdrop)
            entry.backdrop.filterBackdrop(entry.dialog.backdropPartOperations)
            var frame = entry.frame
            // Without authored insets the HTML modal is centred in its viewport.
            let style = entry.dialog.style
            if let left = length(style["left"], entry.backdrop.bounds.width) { frame.origin.x = left }
            else if let right = length(style["right"], entry.backdrop.bounds.width) { frame.origin.x = entry.backdrop.bounds.width - right - frame.width }
            else {
                frame.origin.x = max(0, (entry.backdrop.bounds.width - frame.width) / 2)
            }
            if let top = length(style["top"], entry.backdrop.bounds.height) { frame.origin.y = top }
            else if let bottom = length(style["bottom"], entry.backdrop.bounds.height) { frame.origin.y = entry.backdrop.bounds.height - bottom - frame.height }
            else {
                frame.origin.y = max(0, (entry.backdrop.bounds.height - frame.height) / 2)
            }
            entry.dialog.frame = frame
        }
    }
    private func length(_ value: BatchValue?, _ basis: CGFloat) -> CGFloat? {
        value?.length(basis: basis)
    }
    /// The dialog's stops in tree order, and how many of them come before
    /// `start` when it is a responder in the dialog.
    private func stops(_ dialog: NodeView, start: NSView? = nil) -> (views: [(view: NSView, order: Int)], before: Int?) {
        guard let presenter else { return ([], nil) }
        var views: [(view: NSView, order: Int)] = [], before: Int?, seen = Set<ObjectIdentifier>()
        func walk(_ node: NodeView) {
            guard !node.inert, !node.isHidden, seen.insert(ObjectIdentifier(node)).inserted else { return }
            let view = presenter.keyView(of: node)
            if Presenter.tabbable(node) { views.append((view, node.tabOrder)) }
            else if node === start || view === start { before = views.count }
            for run in node.syncInlineKeyViews() {
                if run.canBecomeKeyView { views.append((run, run.tabOrder)) }
                else if run === start { before = views.count }
            }
            for shape in node.syncSvgKeyViews() {
                if shape.canBecomeKeyView { views.append((shape, shape.tabOrder)) }
                else if shape === start { before = views.count }
            }
            for child in node.childNodes { walk(child) }
            for popover in presenter.menus.following(node) { walk(popover) }
        }
        walk(dialog)
        return (views, before)
    }
    private func candidates(_ dialog: NodeView) -> [NSView] { candidates(stops(dialog).views) }
    private func candidates(_ views: [(view: NSView, order: Int)]) -> [NSView] {
        views.enumerated().sorted { a, b in
            let ai = a.element.order, bi = b.element.order
            let ap = ai > 0 ? ai : Int.max, bp = bi > 0 ? bi : Int.max
            return ap == bp ? a.offset < b.offset : ap < bp
        }.map { $0.element.view } + (entries.last?.sheet?.chrome?.stops ?? []) // then a route's sheet's own buttons
    }
    package func enterFocus() {
        guard let presenter, let dialog = active, let window = dialog.window else { return }
        let candidates = candidates(dialog)
        let autofocus = presenter.carrying("autofocus").first {
            ($0 === dialog || $0.isDescendant(of: dialog)) && $0.props["autofocus"] == "true" && !$0.inert && !$0.disabled && !$0.isHiddenOrHasHiddenAncestor
        }
        let focus = autofocus.map { presenter.keyView(of: $0) } ?? candidates.first ?? dialog
        window.makeFirstResponder(focus)
    }
    private func ownsFocus(_ window: NSWindow) -> Bool {
        guard let owner = focusOwner(window), let viewport = presenter?.viewport else { return true }
        // A sheet's window holds this session's dialog and nothing else.
        if entries.contains(where: { $0.sheet?.window === window }) { return true }
        return owner === viewport || owner.isDescendant(of: viewport) || owner === presenter?.session?.view
    }
    /// Dismissal belongs to the sheet's modal segment; its title-row Back belongs to the pushed route.
    package func dismissalOwner(of dialog: NodeView) -> NodeView { entry(ofRoute: dialog)?.routeBase ?? dialog }

    /// AppKit tests charactersIgnoringModifiers for Command-period before
    /// dispatching to an Escape button. Keep Command's layout there too.
    func appKitEvent(_ event: NSEvent) -> NSEvent {
        guard event.type == .keyDown,
              event.modifierFlags.intersection([.command, .control, .option, .shift]) == .command,
              let characters = event.characters, characters != event.charactersIgnoringModifiers,
              characters == "." || event.charactersIgnoringModifiers == ".",
              let window = event.window,
              window === active?.window || window === presenter?.alerts.sheet else { return event }
        return NSEvent.keyEvent(with: event.type, location: event.locationInWindow,
            modifierFlags: event.modifierFlags, timestamp: event.timestamp, windowNumber: event.windowNumber,
            context: nil, characters: characters, charactersIgnoringModifiers: characters,
            isARepeat: event.isARepeat, keyCode: event.keyCode) ?? event
    }

    /// Escape, and Command-period, which AppKit gives a sheet's Cancel too:
    /// the Mac's close request.
    package static func isCloseRequest(_ event: NSEvent) -> Bool {
        event.keyCode == 53 || event.type == .keyDown && event.characters == "."
            && event.modifierFlags.intersection([.command, .control, .option, .shift]) == .command
    }

    /// Shared by real key delivery and the agent's direct NSWindow delivery.
    func key(_ event: NSEvent) -> Bool {
        guard let dialog = active, event.window === dialog.window else { return false }
        if let window = dialog.window, !ownsFocus(window) { return false }
        // Composition owns Escape and Tab until the input method commits it.
        if (dialog.window?.firstResponder as? NSTextInputClient)?.hasMarkedText() == true { return false }
        if Self.isCloseRequest(event) {
            if event.type == .keyDown, !event.isARepeat,
               entry(ofRoute: dialog) != nil || dismissalOwner(of: dialog).props["closedby"] != "none" {
                dismiss(dialog)
            }
            return true
        }
        // Return is the default button's, when the dialog has one (LLP 1115.000 D7.3).
        if pressDefault(event, in: dialog) { return true }
        if event.type == .keyDown, event.keyCode == 48 {
            // A node that holds the focus and is no stop (the dialog itself, a `tabindex=-1` box) is where Tab
            // starts, as on the page (KeyViewLoopMac.swift's starts): the stop after it in tree order, Shift-Tab
            // the one before it, and past either end the trap's first or last. With the focus given up by a control
            // that became disabled, the start is that control (`Presenter.tabStart`).
            let start = dialog.window.flatMap(focusOwner) ?? presenter?.tabStart
            let (views, before) = stops(dialog, start: start)
            let choices = candidates(views)
            guard let window = dialog.window, !choices.isEmpty else { enterFocus(); return true }
            let backwards = event.modifierFlags.contains(.shift)
            if let before {
                window.makeFirstResponder(backwards ? (before > 0 ? views[before - 1].view : choices[choices.count - 1])
                    : (before < views.count ? views[before].view : choices[0]))
                return true
            }
            let current = focusOwner(window).flatMap { owner -> Int? in
                var ancestor: NSView? = owner
                while let view = ancestor {
                    if let index = choices.firstIndex(where: { $0 === view
                        || ($0 as? NSTextField)?.currentEditor() === window.firstResponder }) { return index }
                    ancestor = view.superview
                }
                return nil
            }
            let index = current.map { ($0 + (backwards ? choices.count - 1 : 1)) % choices.count }
                ?? (backwards ? choices.count - 1 : 0)
            window.makeFirstResponder(choices[index])
            return true
        }
        if let window = dialog.window, focusOwner(window).map({ blocks($0) }) ?? true { enterFocus() }
        return false
    }
    func outside() {
        guard let entry = entries.last,
              presenter?.alerts.presented.map({ $0.order > entry.order }) != true else { return }
        if dismissalOwner(of: entry.dialog).props["closedby"] == "any" { dismiss(entry.dialog) }
    }
    /// The platform's dismissal (Escape, Command-period, a click behind a
    /// `closedby="any"` sheet): a dialog closes unless its `cancel` action
    /// calls `preventDefault()`; a modal route goes back as its stack goes,
    /// which the app decides (BackMac.swift).
    @discardableResult
    func dismiss(_ dialog: NodeView) -> Bool {
        guard let entry = entries.first(where: { $0.dialog === dialog && !$0.leaving }) else { return false }
        guard entry.route else {
            if presenter?.cancelDialog(dialog) == true { return false }
            guard entries.contains(where: { $0 === entry && !$0.leaving }) else { return true }
            close(dialog)
            return true
        }
        guard let navigation = presenter?.navigation, navigation.dismiss(dialog) == nil else { return false }
        return true
    }
    var observation: [String: Any]? {
        presenter?.alerts.observation ?? entries.last { !$0.route }.map {
            ["kind": "dialog", "dialog": Int($0.dialog.id), "closedby": $0.dialog.props["closedby"] ?? "closerequest", "phase": "open",
             "presentation": $0.sheet == nil ? "painted" : "sheet"]
        }
    }
}

final class DialogBackdrop: DialogDim {
    weak var host: DialogHost?
    /// The dialog over it, whose `::backdrop` colour it draws and filter it
    /// lays (LLP 1035.001 D11).
    package weak var dialog: NodeView?
    private var downOutside = false
    override var isFlipped: Bool { true }
    override func draw(_ dirtyRect: NSRect) { (dialog?.backdropColor ?? NSColor.black.withAlphaComponent(0.18)).setFill(); dirtyRect.fill() }
    /// A backdrop is not a control: the click that activates its window does
    /// not also dismiss the dialog (LLP 1115.000 D7.9). The agent's does.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { NodeView.countsFirstMouse(event) }
    private func outside(_ event: NSEvent) -> Bool {
        guard let parent = superview else { return false }
        return hitTest(parent.convert(event.locationInWindow, from: nil)) === self
    }
    override func mouseDown(with event: NSEvent) { downOutside = outside(event) }
    override func mouseUp(with event: NSEvent) {
        defer { downOutside = false }
        if downOutside, outside(event) { host?.outside() }
    }
    override func scrollWheel(with event: NSEvent) {}
}

extension DialogHost {
    /// The entry of a modal route in its sheet.
    package func entry(ofRoute node: NodeView) -> Entry? { entries.first { $0.route && $0.dialog === node } }
    /// Whether the open top modal is a route's sheet, not a dialog.
    package var routeActive: Bool { entries.last?.route == true }

    /// The parent supplies the percentage basis and automatic-size ceiling,
    /// less the sheet's own rows (a route's, or a dialog's whose header they
    /// show). Routes retain authored sizes through Fit; dialogs keep AtMost.
    /// Layout rows stay in the kernel.
    package func block(of entry: Entry) -> HostBlock? {
        guard var most = maximum else { return nil }
        if let chrome = entry.sheet?.chrome { most.height = max(0, most.height - chrome.rows) }
        return entry.route ? .fit(most) : .atMost(most)
    }

    /// The driver's tap on an authored button a sheet's row stands for:
    /// the row's own click. Nil when `node` is no such button.
    func activate(_ node: NodeView) -> Bool? {
        guard let entry = entries.last(where: { $0.sheet?.chrome != nil && ($0.header?.cancel === node || $0.header?.confirm === node) }),
              let chrome = entry.sheet?.chrome else { return nil }
        let button = entry.header?.cancel === node ? (chrome.backButton.isHidden ? chrome.cancelButton : chrome.backButton) : chrome.confirmButton
        guard entry === entries.last, presenter?.alerts.presented == nil, !button.isHidden, button.isEnabled, !node.inert else { return false }
        button.performClick(nil)
        return true
    }

    /// Whether `node` is shown by a sheet's own row: the heading its title, a button its push button.
    package func rowShows(_ node: NodeView) -> String? {
        guard let header = entries.last(where: { $0.sheet?.chrome != nil && $0.header?.stoodFor.isEmpty == false && ($0.header?.heading === node || $0.header?.cancel === node || $0.header?.confirm === node) })?.header else { return nil }
        return header.heading === node ? "title" : "NSButton"
    }

    #if EXACT_AGENT
    /// `state.navigation.sheet` (the agent): the top modal route's presentation.
    var routeObservation: [String: Any]? {
        guard let presenter else { return nil }
        if let entry = entries.last(where: \.route) {
            let id = { (node: NodeView?) -> Any in node.map { Int($0.id) } ?? NSNull() }
            let size = entry.sheet?.window.contentView?.frame.size ?? .zero
            return ["route": Int(entry.dialog.id), "presentation": "sheet", "title": entry.header?.title ?? NSNull(),
                    "cancel": id(entry.header?.cancel), "confirm": id(entry.header?.confirm), "header": entry.header.map { $0.whole ? "projected" : "partly" } ?? "authored",
                    "size": [InspectionValue.r2(size.width), InspectionValue.r2(size.height)], "closedby": dismissalOwner(of: entry.dialog).props["closedby"] ?? "closerequest"]
        }
        return presenter.navigation.paintedModalObservation
    }
    #endif
}
#endif
