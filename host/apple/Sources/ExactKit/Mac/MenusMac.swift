// LLP 1021 D2–D4: button menus project to NSMenu, and so does an
// alertdialog popover of the chooser's shape ("The chooser": actions, at most
// one hide-only cancel, text rows as its message), popped up against its
// invoker by its `position-area` (ChooserMac.swift); a picked item presses
// once, as the menu closes. One in the alert shape (text, a cancel, at most
// three buttons) is `NSAlert` instead, under the agent too (LLP 1115.000 D7.6,
// AlertsMac.swift). Any other popover is an `NSPopover` holding its actual
// subtree, native editors included (LLP 1115.002 D7.3, PopoversMac.swift).
// The driver's own chrome paints it in the session's top layer instead, as
// it was, and paints a menu's shape there under either chrome.
// A popover that holds a modal dialog stays open and inert beneath it.
#if os(macOS)
import AppKit

final class AccessibleMenuItem: NSMenuItem {
    weak var owner: NodeView?
    override func accessibilityAttributeValue(_ attribute: NSAccessibility.Attribute) -> Any? {
        if attribute == .enabled, owner?.ariaUnavailable == true { return false }
        return super.accessibilityAttributeValue(attribute)
    }
}

package final class MenuHost: NSObject {
    var invocationOwner: NodeView?
    private(set) weak var presenter: Presenter?
    final class Entry {
        let popover: NodeView
        /// What it anchors to and closes with when that hides: nil when its own show hid its source (`showNow`).
        weak var source: NodeView?
        /// Its source as shown, which stays its invoker in HTML's popover ancestry once `source` lets it go.
        weak var invoker: NodeView?
        let sourced: Bool
        let invoked: Bool
        /// Shown from a source its own show hid (`showNow`), until that source shows again. Meanwhile the source's
        /// hiding leaves this open; the source's removal, or its route's, closes it.
        var spared: Bool
        let bubbled: Bool
        /// The run of `source` that opened it as its context menu (X77): its anchor.
        let run: UInt32?
        /// Its authored parent: the container of the node it was lifted out
        /// of, as that node has it now. A material's arrival or departure
        /// replaces a node's container (`updateMaterial`) while the popover
        /// is out of it.
        var parent: NSView? { home?.container ?? held }
        private weak var home: NodeView?
        private weak var held: NSView?
        weak var previous: NSView?
        var index: Int
        /// This presentation's rank among dialogs, alerts and popovers.
        var order = 0
        let selection: NSRange?
        let kind: PopoverKind
        /// The dismissible stack it is in: `nil` for a `manual` popover, `.auto` or `.hint` otherwise.
        let stack: PopoverStack?
        package var frame: NSRect
        var placement = PositionArea.History()
        /// The region its option sized it in, as the kernel was told it (`PositionArea.place`).
        var block: HostBlock?
        let layer = PopoverLayer(frame: .zero)
        var menu: NSMenu?
        /// AppKit's popover, while one shows it (PopoversMac.swift).
        var native: NativePopover?
        /// Painted in place of AppKit's popover, menu or alert for good (`paintNative`, `paintAlert`).
        var keepsPainted = false
        /// A `manual` menu painted in place of its `NSMenu` (`paintMenu`, `paintItemMenu`).
        var paintedMenu = false
        /// Whether Escape and outside presses still close this painted `manual` menu, as they closed its `NSMenu`,
        /// without placing it in HTML's `auto` stack.
        var platformDismisses: Bool { paintedMenu && kind == .manual && popover.platformMayDismiss }
        /// The authored Cancel button of a `manual` alert painted in place of its `NSAlert` (`paintAlert`).
        weak var paintedAlertCancel: NodeView?
        /// Remembered `flip-block` side for a block-`anchor()` card (`nil` for other popovers).
        var anchorFlip: Bool?
        var hasFallbacks: Bool
        var hasAnchorCard: Bool
        var focusedItem: NSMenuItem?
        var tracking = false
        /// Painted in place of `NSMenu` (LLP 1021 D4): row clicks carry the native item's `(0, "")`.
        var substitutesMenu = false
        /// An alertdialog presented as a menu: what each action showed.
        var confirmation: Confirmation?
        package init(_ popover: NodeView, kind: PopoverKind, stack: PopoverStack?, source: NodeView?, invoker: NodeView?,
                     previous: NSView?, run: UInt32?, bubbled: Bool = false, spared: Bool = false) {
            assert(kind == .manual ? stack == nil : stack != nil, "an auto or hint popover joins a stack, a manual one joins none")
            assert(kind != .hint || stack == .hint, "a hint always joins the hint stack")
            assert(source == nil || source === invoker, "a popover anchors to its invoker or to nothing")
            assert(!spared || (invoker != nil && source == nil), "only an anchorless invoked popover is spared")
            self.popover = popover; self.kind = kind; self.stack = stack
            self.source = source; self.invoker = invoker; sourced = source != nil
            invoked = invoker != nil; self.spared = spared
            self.previous = previous; self.run = run
            self.bubbled = bubbled
            held = popover.superview
            if let node = popover.nodeSuperview, node.container === held { home = node }
            index = held?.subviews.firstIndex(of: popover) ?? 0
            frame = popover.frame
            hasFallbacks = popover.style["position_try_fallbacks"] != nil
            hasAnchorCard = popover.usesAnchorCard
            selection = ((previous as? NSTextField)?.currentEditor() as? NSTextView)?.selectedRange()
                ?? (previous as? NSTextView)?.selectedRange()
        }
    }
    private(set) var entries: [Entry] = []
    /// Painted in the page's top layer, not AppKit's popover: the driver's
    /// own chrome, and a test of that presentation.
    var painted = ExactEnv.authoredChrome
    /// Paints menus and choosers instead of tracking `NSMenu`: the agent's driver, and tests of it.
    var paintsMenus = ExactEnv.agentMode
    /// Whether `node` sits inside an open painted popover standing in for `NSMenu`.
    func inSubstitutedMenu(_ node: NodeView) -> Bool {
        entries.contains { $0.substitutesMenu && node.isDescendant(of: $0.popover) }
    }
    /// Popovers AppKit is still taking away (PopoversMac.swift).
    var leaving: [NativePopover] = []
    /// The click with which AppKit closed an invoker's own popover.
    var dismissedByClick: (source: ObjectIdentifier, click: Int)?
    /// Confirmations whose chosen item awaits its turn (ChooserMac.swift),
    /// and picked button-menu items: each batch revalidates them, and one
    /// that stops showing what is there is cancelled for good.
    var choosing: [Confirmation] = []
    private var picking: [Pick] = []
    private var notedMenuShapes: [UInt32: String] = [:]
    private var nativeTracking = 0
    private var afterTracking: [() -> Void] = []
    /// Main-queue work continues during native tracking; only the chosen
    /// item's action waits until popUp has unwound and the menu's popover
    /// has closed (`closed`), then runs in that same turn, as AppKit sends a
    /// menu item's action before `popUp` returns. A next turn let VoiceOver
    /// ask where the focus was between the menu's close and the action: it
    /// re-read the page's focused field, at length, and never named the
    /// dialog the action opened (realinput-1017k H-9).
    func afterNativeTracking(_ work: @escaping () -> Void) {
        if nativeTracking > 0 { afterTracking.append(work) }
        else { DispatchQueue.main.async(execute: work) }
    }
    /// `click`, a pointer's press that asked for a context menu, pops it up as
    /// AppKit pops up a view's `menu(for:)`: its top left at the pointer, the
    /// pointer just outside it, so no row is highlighted and the press's
    /// release chooses nothing (a quick one leaves the menu open, a held one
    /// closes it). `popUp(positioning:at:in:)` is a pop-up button's
    /// presentation: it puts the pointer in the first row, where a release half
    /// a second after the press chooses it. The press is restated at `point`
    /// in `source`'s window, which one bubbled from a popover's own window is
    /// not in.
    private func track(_ menu: NSMenu, positioning item: NSMenuItem? = nil, at point: NSPoint, in source: NodeView,
                       click: NSEvent? = nil, entry: Entry, valid: () -> Bool, closed: () -> Void) {
        // The release can close this presentation or change what its source invokes.
        presenter?.pointerSource?.pointerReleased(click)
        guard entries.contains(where: { $0 === entry }), live(entry.popover), live(source),
              source.window != nil, source.presenter === presenter, valid() else { closed(); return }
        nativeTracking += 1
        if let click, [.rightMouseDown, .leftMouseDown].contains(click.type), let window = source.window,
           let press = NSEvent.mouseEvent(with: click.type, location: source.convert(point, to: nil), modifierFlags: click.modifierFlags,
                                          timestamp: click.timestamp, windowNumber: window.windowNumber, context: nil,
                                          eventNumber: click.eventNumber, clickCount: click.clickCount, pressure: click.pressure) {
            // The author's rows alone: AppKit appends Services to a contextual
            // menu whose view can send them (`validRequestor`), as a paragraph
            // can while the page has a selection.
            menu.allowsContextMenuPlugIns = false
            NSMenu.popUpContextMenu(menu, with: press, for: source)
        } else {
            menu.popUp(positioning: item, at: point, in: source)
        }
        nativeTracking -= 1
        closed()
        if nativeTracking == 0 {
            let work = afterTracking; afterTracking.removeAll()
            for action in work { action() }
        }
    }
    /// Each popover's presentation count: a choice made in one presentation
    /// never dispatches once the popover has been presented again.
    private var presentations: [UInt32: Int] = [:]
    func presentation(of pop: NodeView) -> Int { presentations[pop.id] ?? 0 }
    func recordPresentation(of pop: NodeView) {
        presentations[pop.id, default: 0] += 1
        revalidate()
    }
    private var popovers: [UInt32: NodeView] = [:]
    /// LLP 1080.001 D3: an open popover's layer, and the popovers this host
    /// hides while closed or lifts while open.
    func inspectionOwns(_ view: NSView) -> Bool { entries.contains { $0.layer === view } }
    func hides(_ node: NodeView) -> Bool { node.props["popover"] != nil || node.props["semanticTag"] == "dialog" }
    func projects(_ node: NodeView) -> Bool { entries.contains { $0.popover === node } }
    private var pointerDown: (button: Int, ancestor: UInt32?, manualKept: Set<UInt32>, press: Int)?
    private var pressCount = 0
    private var escapeHeld = false
    var presented: [NodeView] { entries.filter { $0.menu == nil }.map(\.popover) }
    /// Only popovers opened after the front modal can respond to input.
    var aboveModal: ArraySlice<Entry> {
        let modal = presenter?.dialogs.modalOrder ?? 0
        let below = entries.lastIndex { $0.order <= modal }
        return entries[(below.map { $0 + 1 } ?? 0)...]
    }
    /// Both dismissible stacks (`auto` and `hint`) above the front modal, in opening order.
    private var dismissible: [Entry] { aboveModal.filter { $0.stack != nil } }
    /// Whether a pointer press can begin light dismissal of a stacked popover or a painted `manual` menu.
    private var hasDismissiblePopover: Bool { aboveModal.contains { $0.stack != nil || $0.platformDismisses } }
    /// Whether Escape closes `entry` through a handed-off platform binding (a painted `manual` menu, or a painted
    /// `manual` alert's eligible Cancel button) without placing it in HTML's `auto` stack.
    func platformEscapes(_ entry: Entry) -> Bool {
        if entry.platformDismisses { return true }
        guard entry.kind == .manual, let cancel = entry.paintedAlertCancel,
              entry.popover.props["closedby"] != "none", entry.popover.platformMayDismiss,
              live(cancel), !cancel.disabled, !cancel.inert, !cancel.isHiddenOrHasHiddenAncestor,
              cancel.isDescendant(of: entry.popover), !cancel.handlers.contains("press"),
              presenter?.invocation(of: cancel)?.closes(entry.popover, modally: false) == true else { return false }
        return true
    }
    private enum EscapeTarget {
        case popover(NodeView)
        case alert(NodeView?)
    }
    /// The topmost target above the front modal that Escape dismisses: HTML's open stacks (including an unentered
    /// `auto` alert or tracked item menu), an active `NSAlert` whose Cancel answers Escape, and any painted
    /// `manual` menu or alert with an active platform Escape binding, by opening rank.
    private var topEscapeTarget: EscapeTarget? {
        let modalOrder = presenter?.dialogs.modalOrder ?? 0
        let alert = presenter?.alerts.presented.flatMap { !$0.withdrawn && $0.order > modalOrder ? $0 : nil }
        let popoverFloor = alert.flatMap { !$0.popover ? $0.order : nil } ?? modalOrder
        var best: (order: Int, target: EscapeTarget)?
        if let top = stacked(aboveModalOnly: true).last, top.order > popoverFloor {
            best = (top.order, .popover(top.node))
        }
        if let entry = aboveModal.last(where: platformEscapes), entry.order > popoverFloor,
           best.map({ entry.order > $0.order }) ?? true {
            best = (entry.order, .popover(entry.popover))
        }
        if let alert, presenter?.alerts.canEscape(alert) == true,
           best.map({ alert.order >= $0.order }) ?? true {
            best = (alert.order, .alert(alert.node))
        }
        return best?.target
    }

    /// An open popover in one of HTML's two stacks: an entry's, or one no entry holds (`unentered`).
    private typealias Stacked = (node: NodeView, kind: PopoverKind, stack: PopoverStack, order: Int, invoker: NodeView?)
    /// What is in a stack but in no entry, where a plan that closes it ends it (`closeEntry`): an alert-shaped `auto`
    /// popover AppKit presents as `NSAlert` (AlertsMac.swift), and the toolbar's or status item's menu AppKit tracks
    /// (`itemMenu`). Each stays hidden where it was authored, so a popover authored inside one has it as an ancestor.
    private var unentered: [Stacked] {
        var members: [Stacked] = []
        if let owner = presenter?.alerts.presented, owner.popover, !owner.withdrawn, let node = owner.node,
           let kind = owner.popoverKind, let stack = owner.stack {
            members.append((node, kind, stack, owner.order, owner.invoker))
        }
        if let menu = itemMenu, let pop = menu.shows, let kind = menu.kind, let stack = menu.stack {
            members.append((pop, kind, stack, menu.order, menu.source))
        }
        return members
    }
    /// HTML's two stacks: the stacked ones in scope and what no entry holds, in opening order.
    private func stacked(aboveModalOnly: Bool = false) -> [Stacked] {
        let minOrder = aboveModalOnly ? (presenter?.dialogs.modalOrder ?? 0) : 0
        let scope: ArraySlice<Entry> = aboveModalOnly ? aboveModal : entries[...]
        let entered: [Stacked] = scope.compactMap { e in e.stack.map { (e.popover, e.kind, $0, e.order, e.invoker) } }
        let extra = minOrder > 0 ? unentered.filter { $0.order > minOrder } : unentered
        return (entered + extra).sorted { $0.order < $1.order }
    }
    private func stackItems(_ open: [Stacked]) -> [PopoverStacks.Item] { open.map { PopoverStacks.Item(id: $0.node.id, stack: $0.stack) } }

    /// HTML's `nearest inclusive open popover` among `open`: the first walking `parent(of:)` from `view`. It skips
    /// `manual` popovers, which are in no stack, and stops at the first stacked one rather than walking past it.
    private func nearestOpenPopover(of view: NSView, in open: [Stacked]) -> Stacked? {
        ancestors(of: view).lazy.compactMap { v in open.first { $0.node === v } }.first
    }

    /// Direct stacked open popover ancestors of `pop` / `source` in `open`.
    private func directOpenAncestors(of pop: NodeView, source: NodeView?, in open: [Stacked]) -> [Stacked] {
        var out: [Stacked] = []
        if let parentView = parent(of: pop), let anc = nearestOpenPopover(of: parentView, in: open), anc.node !== pop {
            out.append(anc)
        }
        if let source, let anc = nearestOpenPopover(of: source, in: open), anc.node !== pop, !out.contains(where: { $0.node === anc.node }) {
            out.append(anc)
        }
        return out
    }

    /// Whether `.hint`-stack member `childID` is nested under `.auto`-stack member `ancestorID`
    /// along direct open ancestors within `.hint`, never walking past an `.auto` popover or through
    /// a `manual` popover's invoker.
    private func isNested(_ childID: UInt32, in ancestorID: UInt32, open: [Stacked]) -> Bool {
        guard let child = open.first(where: { $0.node.id == childID }) else { return false }
        // The child, then each hint in `open` once.
        var queue = [child], seen: Set<UInt32> = [childID], index = 0
        while index < queue.count, index <= open.count {
            let current = queue[index]; index += 1
            for anc in directOpenAncestors(of: current.node, source: current.invoker, in: open) {
                if anc.node.id == ancestorID { return true }
                if anc.stack == .hint, seen.insert(anc.node.id).inserted { queue.append(anc) }
            }
        }
        return false
    }
    /// Puts `entry` among the open popovers at its rank; `aboveModal` reads them in that order.
    func insertByOrder(_ entry: Entry) {
        entries.insert(entry, at: entries.firstIndex { $0.order > entry.order } ?? entries.count)
    }

    private func closeByIDs(_ ids: [UInt32], restoreFocus: Bool) {
        for id in ids {
            let pop = entries.first(where: { $0.popover.id == id })?.popover ?? unentered.first { $0.node.id == id }?.node
            if let pop { closeEntry(pop, restoreFocus: restoreFocus) }
        }
    }

    /// What showing a popover settled: the stack it joins (nil for a `manual` one), and whether a popover closed
    /// by the show contained and hid its source.
    struct Settled {
        let stack: PopoverStack?
        let spared: Bool
    }
    /// HTML's `show popover` up to the append: closes what showing `pop` closes, and returns the stack it joins. A
    /// close runs handlers (a blur's) that can show or hide popovers, so the plan is made again until it closes
    /// nothing; nil, said, when it never settles. A hint's show then paints what AppKit presents over it
    /// (`paintNative`), which can run handlers too, and plans again.
    func prepareShow(_ pop: NodeView, kind: PopoverKind, source: NodeView?, allowHiddenSource: Bool = false) -> Settled? {
        var sourceClosed = false
        var expectedTail: [UInt32]?
        var extraRounds = 0
        // Each initially open popover may close once without counting as a handler round, plus up to
        // `showPlanRounds` handler-induced replans or native handoffs.
        let stepLimit = stacked(aboveModalOnly: true).count + Self.showPlanRounds * 4 + 1
        for _ in 0..<stepLimit {
            if sourceClosed, let source, live(source), sourceVisible(source) { sourceClosed = false }
            // Revalidate before every close and after every handoff: a close's blur handler may open, close,
            // mutate or hide `pop` or its source, so a show no longer valid closes nothing more.
            guard live(pop), source.map(live) ?? true, connected(pop), source.map(connected) ?? true,
                  !showsAsPopover(pop), !showsModally(pop), pop.popoverKind == kind,
                  !pop.inert, pop.style["display"]?.string != "none",
                  allowHiddenSource || kind == .manual || sourceClosed || source.map(sourceVisible) ?? true else { return nil }
            let open = stacked(aboveModalOnly: true)
            let direct = Set(directOpenAncestors(of: pop, source: source, in: open).map(\.node.id))
            let plan = PopoverStacks.showPlan(kind: kind, open: stackItems(open), isAncestor: { direct.contains($0) },
                                              nestedIn: { self.isNested($0, in: $1, open: open) })
            if let first = plan.close.first {
                if let tail = expectedTail, plan.close != tail {
                    extraRounds += 1
                    if extraRounds >= Self.showPlanRounds { break }
                }
                expectedTail = Array(plan.close.dropFirst())
                guard let closed = entries.first(where: { $0.popover.id == first })?.popover
                    ?? unentered.first(where: { $0.node.id == first })?.node else {
                    extraRounds += 1
                    if extraRounds >= Self.showPlanRounds { break }
                    continue
                }
                if let source, !sourceClosed, sourceVisible(source), contains(closed, source) { sourceClosed = true }
                closeEntry(closed, restoreFocus: false)
            } else if kind == .hint, paintNative(under: paintWindow(pop, from: source)) {
                expectedTail = nil
                extraRounds += 1
                if extraRounds >= Self.showPlanRounds { break }
            } else {
                return Settled(stack: plan.stack, spared: sourceClosed && source.map { !sourceVisible($0) } == true)
            }
        }
        presenter?.session?.log("popover \(pop.props["id"] ?? "\(pop.id)") refused: what its showing closed opened other popovers \(Self.showPlanRounds) times")
        return nil
    }
    /// Plans one show makes before it is refused. Two suffice when no handler runs (one closes, the next
    /// finds nothing); each popover a close's handler opens, and a hint's painting of what is over it, takes one more.
    private static let showPlanRounds = 8
    /// The window a painted `pop` shown from `source` goes in: the source's while it shows, else the one `pop` was
    /// authored in, else the page's.
    func paintWindow(_ pop: NodeView, from source: NodeView?) -> NSWindow? {
        guard let presenter else { return nil }
        let anchor = source.flatMap { sourceVisible($0) ? $0 : nil }
        return (anchor?.window ?? parent(of: pop)?.window).flatMap { presenter.hosts($0) ? $0 : nil } ?? presenter.viewport.window
    }
    /// What AppKit presents in a window of its own over `window`, where a hint is painted, and leaves open. AppKit
    /// draws an NSMenu, an NSPopover and an alert's sheet over the page, and an NSMenu's tracking loop and an alert's
    /// sheet take Escape before any public API sees it. Each is painted in its place, still open and with no
    /// `toggle`, so the hint draws over it and Escape closes the hint first, as in HTML. Already-painted entries
    /// stay painted so a style update cannot raise one over the hint. One shown from a status item stays AppKit's:
    /// nothing painted can show at the menu bar. True when a presentation changed.
    private func paintNative(under window: NSWindow?) -> Bool {
        guard let presenter else { return false }
        var changed = itemMenu.map(paintItemMenu) ?? false
        for entry in Array(aboveModal) where entries.contains(where: { $0 === entry }) {
            if entry.menu == nil, entry.native == nil {
                entry.keepsPainted = true
                continue
            }
            guard entry.invoker.map(presenter.statusItems.places) != true else { continue }
            if entry.menu != nil { paintMenu(entry) }
            else if let native = entry.native, native.window !== window, !entry.keepsPainted { paintInPlace(entry) }
            else { continue }
            changed = true
        }
        if let owner = presenter.alerts.presented, owner.popover, !owner.withdrawn {
            paintAlert(owner)
            changed = true
        }
        return changed
    }
    /// Native popover windows eligible to hold the keyboard, front first.
    var focusWindows: [NSWindow] { aboveModal.reversed().compactMap { $0.native?.window } }

    /// A press belongs to the modal it began under, and native windows follow the new scope.
    func modalChanged() {
        pointerDown = nil
        syncModalWindows()
    }

    /// A new modal (`dialog`: a dialog's node, an alert's, a modal route's) closes the `auto` and `hint`
    /// popovers above the front modal that do not hold it, as HTML's `showModal` hides every one that is no
    /// ancestor of the dialog. It closes the native menus too, which AppKit tracks over everything. A `manual`
    /// popover stays open beneath the dialog, as in HTML. What is beneath the front modal stays as it is.
    func closeOutside(_ dialog: NodeView) {
        for entry in aboveModal.reversed() where (entry.stack != nil || entry.menu != nil) && !containsThroughInvokers(entry.popover, dialog) {
            closeEntry(entry.popover, restoreFocus: false)
        }
        // A popover AppKit is still taking away gives its subtree back now: in its window it would be outside the modal.
        for old in leaving { dismiss(old, immediately: true) }
        // An alert holds no dialog. A stacked popover's closes. A `manual` one's is painted beneath (`paintAlert`)
        // once what closed has given its source back, so its layer goes in no window that has gone.
        if let owner = presenter?.alerts.presented, owner.popover, !owner.withdrawn, let node = owner.node {
            if owner.stack != nil { closeEntry(node, restoreFocus: false) } else { paintAlert(owner) }
        }
        clearMenuInteraction()
    }
    /// A popover's alert painted at its rank and in its stack: a `manual` one beneath a new modal, which leaves it
    /// open (`closeOutside`), and any under a hint (`paintNative`). Still presented, it would take the keys and
    /// presses of what is over it, and ending its sheet would end a dialog's sheet that AppKit attached to it. It
    /// stays open as it leaves its sheet (`AlertHost.unsheet`), painted before its prompt commits, whose `change`
    /// handlers may then hide or change it as they would any open popover.
    private func paintAlert(_ owner: AlertHost.Presented) {
        guard let presenter, let pop = owner.node, let kind = owner.popoverKind,
              let window = paintWindow(pop, from: owner.source) else { return }
        let entry = Entry(pop, kind: kind, stack: owner.stack, source: owner.source, invoker: owner.invoker,
                          previous: focusOwner(window), run: nil, spared: owner.spared)
        entry.order = owner.order
        entry.keepsPainted = true
        if kind == .manual { entry.paintedAlertCancel = presenter.alerts.cancelButton(of: owner) }
        presenter.alerts.unsheet(owner) {
            insertByOrder(entry)
            paint(entry, in: window)
        }
        guard entries.contains(where: { $0 === entry }) else { return }
        layout()
        refresh()
    }
    /// Modal accessibility includes an external popover opened from the
    /// modal, and popovers opened from that popover, as the focus scope does;
    /// never one drawn nowhere (`rendersNothing`).
    func presented(within ancestor: NSView) -> [NodeView] {
        entries.filter { $0.menu == nil && !rendersNothing($0.popover, in: $0.stack) && containsThroughInvokers(ancestor, $0.popover) }
            .map(\.popover)
    }

    /// An open popover also connects its subtree to the invoker's authored ancestors.
    private func containsThroughInvokers(_ ancestor: NSView, _ view: NSView) -> Bool {
        var seen = Set<ObjectIdentifier>()
        func belongs(_ view: NSView) -> Bool {
            if contains(ancestor, view) { return true }
            for entry in entries where contains(entry.popover, view) {
                guard seen.insert(ObjectIdentifier(entry.popover)).inserted, let invoker = entry.invoker else { continue }
                if belongs(invoker) { return true }
            }
            return false
        }
        return belongs(view)
    }
    package init(presenter: Presenter) { self.presenter = presenter }
    /// A toolbar or status item's menu while AppKit tracks it (`trackingBegan`).
    weak var itemMenu: InvokerMenu?

    package func isOpen(_ node: NodeView) -> Bool { entries.contains { $0.popover === node } || itemMenu?.shows === node }
    /// Open as a popover, here or as the alert a confirmation becomes
    func showsAsPopover(_ node: NodeView) -> Bool { isOpen(node) || presenter?.alerts.isOpenAsPopover(node) == true }
    /// Open by `show-modal`, which HTML's popover commands leave open
    private func showsModally(_ node: NodeView) -> Bool {
        (presenter?.alerts.isOpen(node) == true || presenter?.dialogs.owns(node) == true) && !showsAsPopover(node)
    }
    /// `entry` out of the open popovers while `body` runs (PopoversMac.swift).
    func apart(_ entry: Entry, _ body: () -> Void) {
        guard let index = entries.firstIndex(where: { $0 === entry }) else { return body() }
        entries.remove(at: index)
        body()
        entries.insert(entry, at: min(index, entries.count))
    }
    /// A focus command in the opening action chooses AppKit's initial row.
    /// The authored subtree stays hidden while NSMenu presents its items.
    package func focus(_ node: NodeView, preventScroll: Bool = false) -> Bool {
        guard let entry = entries.last(where: { $0.menu != nil && contains($0.popover, node) }),
              let item = entry.menu?.items.first(where: { ($0 as? AccessibleMenuItem)?.owner === node }) else { return false }
        if preventScroll {
            presenter?.session?.log("focus refused: preventScroll cannot position a macOS native menu item")
            return true
        }
        guard !entry.tracking else {
            presenter?.session?.log("focus refused: NSMenu accepts an initial row in the opening action, not a new highlight during tracking")
            return true
        }
        if item.isEnabled { entry.focusedItem = item }
        return true
    }
    /// The alertdialog the open menu presents, if one does.
    var presentedConfirmation: Confirmation? { entries.last?.confirmation }
    func owns(_ node: NodeView) -> Bool { entries.contains { $0.popover === node && $0.menu == nil } }
    /// Input inheritance follows the authored tree after top-layer reparenting.
    package func parent(of view: NSView) -> NSView? { authoredParent(of: view) ?? view.superview }
    /// An open popover's authored parent, nil for any other view.
    func authoredParent(of view: NSView) -> NSView? {
        entries.first(where: { $0.popover === view && $0.menu == nil })?.parent
    }
    /// Open popovers whose authored parent is `parent`, for downward accessibility walks.
    func hostedPopovers(under parent: NSView) -> [NodeView] {
        guard !entries.isEmpty else { return [] }
        return entries.compactMap { $0.menu == nil && $0.parent === parent ? $0.popover : nil }
    }
    private func ancestors(of view: NSView) -> UnfoldFirstSequence<NSView> {
        sequence(first: view, next: { self.parent(of: $0) })
    }
    package func contains(_ ancestor: NSView, _ view: NSView) -> Bool {
        ancestors(of: view).contains { $0 === ancestor }
    }
    /// HTML's sequential focus scope follows the invoker, even when the
    /// popover was authored elsewhere. Never add a focus trap here.
    func following(_ source: NodeView) -> [NodeView] {
        // One in a window of its own is a Tab loop of its own, as AppKit's popover is; one drawn nowhere is in none.
        entries.filter { $0.source === source && $0.menu == nil && $0.native == nil && !rendersNothing($0.popover, in: $0.stack) }
            .map(\.popover)
    }
    func live(_ node: NodeView) -> Bool { presenter?.views[node.id] === node }
    /// In the page: under its root, a block's root (a route in a split's
    /// pane) by the node it is declared under, or in a presented dialog.
    /// Only whether it is in the page goes through the block's home; what
    /// hides it or makes it inert stays where it is shown.
    func connected(_ view: NSView) -> Bool {
        guard let presenter else { return false }
        let out = { (at: NSView) -> NSView? in
            self.authoredParent(of: at) ?? (at as? NodeView).flatMap { presenter.blocks.owns($0) ? presenter.blocks.parent(of: $0) : nil } ?? at.superview
        }
        let paged = sequence(first: view, next: out).contains { $0 === presenter.root }
        return paged || presenter.dialogs.presented.contains { contains($0, view) }
    }
    /// Whether `view` is hidden on its authored path, or, `byRoute`, whether a route on that path has left: one
    /// behind a presentation, or switched away from (`routeInert`).
    func hidden(_ view: NSView, byRoute: Bool = false) -> Bool {
        ancestors(of: view).contains { ancestor in
            let node = ancestor as? NodeView
            return byRoute ? node?.routeInert == true : ancestor.isHidden || node?.style["display"]?.string == "none"
        }
    }
    func focusOwner(_ window: NSWindow) -> NSView? {
        guard let view = window.firstResponder as? NSView else { return nil }
        return (view as? NSTextView).flatMap { $0.isFieldEditor ? $0.delegate as? NSView : nil } ?? view
    }
    /// Whether open `pop`, in `stack`, renders nothing, as HTML renders nothing of a popover whose authored
    /// parent is hidden (a panel its own showing closed, say). It is painted with its layer hidden
    /// (`syncUnrendered`), never AppKit's popover, menu or alert, which cannot be hidden in place; one of those
    /// whose parent hides later closes (`sync`). A `manual` popover stays drawn, as it was.
    func rendersNothing(_ pop: NodeView, in stack: PopoverStack?) -> Bool {
        stack != nil && parent(of: pop).map { hidden($0) } == true
    }
    /// Hides or shows each painted popover's layer as its parent hides or shows. True when one changed.
    @discardableResult private func syncUnrendered() -> Bool {
        var changed = false
        for entry in entries where entry.menu == nil && entry.native == nil {
            let hide = rendersNothing(entry.popover, in: entry.stack)
            if entry.layer.isHidden != hide { entry.layer.isHidden = hide; changed = true }
        }
        return changed
    }
    func refresh() {
        guard let presenter else { return }
        syncUnrendered()
        presenter.inputGates.refresh(Array(presenter.views.values))
        presenter.topLayerChanged()
        presenter.syncKeyViewLoop()
        presenter.syncAccessibility()
        presenter.shortcuts.sync()
    }
    /// The popover `source` shows, hides or toggles, as HTML resolves it
    /// (`Invocation`); nil for a dialog's commands, which `DialogHost` runs.
    func popoverInvocation(_ source: NodeView) -> Invocation? {
        guard let invocation = presenter?.invocation(of: source),
              [.show, .hide, .toggle].contains(invocation.action) else { return nil }
        return invocation
    }
    /// A native invoker anchors to its actual button frame, including AppKit's
    /// alignment insets, rather than the node's layout box (D13); a run of
    /// a paragraph, to its lines' bounds, as an inline element's box is.
    func anchor(_ source: NodeView, in view: NSView, run: UInt32? = nil) -> NSRect {
        // A button the window's bar or menu bar shows has no box in the page (LLP 1115.002 D2, LLP 1133.025 D4).
        if run == nil {
            if let bar = presenter?.toolbar.anchor(of: source, in: view) { return bar }
            if let status = presenter?.statusItems.anchor(of: source, in: view) { return status }
        }
        if let run, let text = presenter?.inlineText(run) {
            let lines = source.inlineRects(text).reduce(CGRect.null) { $0.union($1) }
            if !lines.isNull { return source.convert(lines, to: view) }
        }
        if run == nil, let button = presenter?.controls.controls[source.id] as? NativeButtonMac {
            return button.convert(button.bounds, to: view)
        }
        return source.convert(source.bounds, to: view)
    }
    /// What activating `source` does once its own handler has run: the
    /// surviving button's invocation then, as HTML resolves the target after
    /// the event's listeners (a handler may retarget it, or give it one).
    func command(_ source: NodeView, fromNativeMenu: Bool = false, bubbled: Bool = false) -> (() -> Void)? {
        guard let presenter, source.isButton, !source.disabled, !(bubbled ? source.authoredInert : source.inert),
              fromNativeMenu || !source.isHiddenOrHasHiddenAncestor || presenter.toolbar.contains(source) || presenter.statusItems.visible(source),
              popoverInvocation(source) != nil || source.handlers.contains("press") else { return nil }
        return { [weak self, weak source] in
            guard let self, let source else { return }
            let bubbled = bubbled && self.presenter?.dialogs.isBehindModal(source) == true
            guard self.live(source), !(bubbled ? source.authoredInert : source.inert), !source.disabled,
                  let invocation = self.popoverInvocation(source), self.live(invocation.target), !bubbled || !invocation.target.inert,
                  !self.showsModally(invocation.target) else { return }
            let pop = invocation.target
            if invocation.action == .hide || (invocation.action == .toggle && self.showsAsPopover(pop)) { self.close(pop) }
            // AppKit closed it with this very click on its invoker: a toggle leaves it closed.
            else if invocation.action == .show || !self.closedByThisClick(source) { self.show(pop, from: source, bubbled: bubbled, pressed: true) }
        }
    }
    /// Whether `source`'s popover command only hides its popover, as a menu
    /// row's `popovertargetaction="hide"` does.
    func onlyHides(_ source: NodeView) -> Bool { popoverInvocation(source)?.action == .hide }
    func opens(_ source: NodeView, _ pop: NodeView) -> Bool {
        popoverInvocation(source).map { $0.opens && $0.target === pop } ?? false
    }
    func sourceVisible(_ source: NodeView) -> Bool {
        guard let presenter else { return false }
        return !hidden(source) || presenter.toolbar.contains(source) || presenter.statusItems.visible(source)
    }
    /// Whether `invoker` still holds open a popover shown from it that anchors to nothing, its own show having hidden
    /// it (`showNow`): live and in the page, and while `spared`, in an active route. Once it shows again `spared`
    /// ends, and its hiding then closes a popover in a stack as any source's does.
    func invokerHolds(_ invoker: NodeView, spared: inout Bool, stack: PopoverStack?) -> Bool {
        if spared, live(invoker), sourceVisible(invoker) { spared = false }
        return live(invoker) && connected(invoker) && (spared ? !hidden(invoker, byRoute: true) : stack == nil || sourceVisible(invoker))
    }
    /// `source` can still open `pop` in this presenter's window: live,
    /// enabled, not inert, shown (or a toolbar's or status item's), and, for an invoker, pointing at it.
    func invokes(_ source: NodeView, _ pop: NodeView, requiringTarget: Bool = true, bubbled: Bool = false, spared: Bool = false) -> Bool {
        guard let presenter, presenter.viewport.window != nil else { return false }
        let bubbled = bubbled && presenter.dialogs.isBehindModal(source)
        let visible = spared ? (connected(source) && !hidden(source, byRoute: true)) : sourceVisible(source)
        return live(source) && live(pop) && presenter.hosts(source.window) && !source.disabled
            && !(bubbled ? source.authoredInert : source.inert) && (!bubbled || !pop.inert)
            && (!requiringTarget || opens(source, pop)) && visible
    }
    /// A choice awaiting its turn is checked as each batch lands and as a
    /// popover is presented again: one a change has invalidated is
    /// cancelled for good, even if a later batch undoes the change.
    private func revalidate() {
        for owner in choosing where !valid(owner) { owner.cancel() }
        choosing.removeAll { $0.chosen == nil }
        for pick in picking where !valid(pick) { pick.cancelled = true }
        picking.removeAll { $0.cancelled }
    }
    /// In its turn among AppKit's sheet calls, as `show` is: a `hidePopover` asked after a `showPopover` that
    /// waits there follows it.
    func action(_ name: String, _ args: [Any]) {
        presenter?.noteSharedIDs(name, args)
        let picked = pickedMenuRow
        SheetTransitions.perform { [weak self, weak row = picked?.row, weak opener = picked?.opener] in
            self?.actionNow(name, args, picked: row.flatMap { r in opener.map { (r, $0) } })
        }
    }
    private func actionNow(_ name: String, _ args: [Any], picked: (row: NodeView, opener: NodeView)? = nil) {
        guard let presenter, let id = args.first as? String,
              let pop = presenter.element(named: id), pop.props["popover"] != nil else {
            self.presenter?.session?.log("\(name) refused: no popover has that id"); return
        }
        let sourceId = args.count > 1 ? args[1] as? String : nil
        let resolved = sourceId.flatMap(presenter.popoverSource(named:))
        if sourceId != nil && resolved == nil { presenter.session?.log("\(name) refused: no source has that id"); return }
        if showsModally(pop) { presenter.session?.log("\(name) ignored: \(id) is open as a modal dialog"); return }
        let open = showsAsPopover(pop)
        if name == "hidePopover" || name == "togglePopover" && open { close(pop) }
        else if !open {
            let opener = resolved.flatMap { $0.run == nil && $0.view === picked?.row ? picked?.opener : nil }
            show(pop, from: resolved?.view, run: resolved?.run, pickedOpener: opener)
        }
    }
    /// A popover, a menu or an alert opens in its turn among AppKit's sheet calls, after the sheets that wait to
    /// arrive (LLP 1115.002 D7.5): asked for while a sheet comes or goes, it opens over what is then there.
    /// `pressed`: `row` is a button whose own popover command asks for it (`command`), not a `source=`.
    func show(_ pop: NodeView, from row: NodeView?, run: UInt32? = nil, contextMenu: Bool = false, bubbled: Bool = false,
              pressed: Bool = false, pickedOpener: NodeView? = nil) {
        let invoked = row != nil, incarnation = row?.incarnation
        let opener = pickedOpener ?? row.flatMap { pickedMenuRow?.row === $0 ? pickedMenuRow?.opener : nil }
        SheetTransitions.perform { [weak self, weak pop, weak row, weak opener] in
            self?.presenter?.dialogs.afterArrivals { [weak self, weak pop, weak row, weak opener] in
                guard let self, let pop, !invoked || (row != nil && row?.incarnation == incarnation) else { return }
                showNow(pop, from: row, run: run, contextMenu: contextMenu, bubbled: bubbled, pressed: pressed, pickedOpener: opener)
            }
        }
    }
    /// `entry`'s NSMenu painted in its place under a hint (`paintNative`). A `manual` one stays out of HTML's stacks,
    /// while `paintedMenu` keeps its platform Escape and outside-click dismissal while `platformMayDismiss` holds.
    private func paintMenu(_ entry: Entry) {
        guard let menu = entry.menu, let window = paintWindow(entry.popover, from: entry.source) else { return }
        entry.menu = nil
        entry.keepsPainted = true
        if entry.kind == .manual { entry.paintedMenu = true }
        entry.tracking = false
        entry.confirmation?.cancel()
        entry.confirmation = nil
        entry.frame = entry.popover.frame
        if let parent = entry.parent, let at = parent.subviews.firstIndex(of: entry.popover) { entry.index = at }
        paint(entry, in: window)
        entry.layer.isHidden = rendersNothing(entry.popover, in: entry.stack)
        menu.cancelTrackingWithoutAnimation()
        layout()
        refresh()
    }
    /// Paint `entry` in `window`, hiding its layer when `unrendered`, and focus an authored `autofocus` descendant.
    private func finishPainted(_ entry: Entry, unrendered: Bool, in window: NSWindow) {
        guard let presenter else { return }
        paint(entry, in: window)
        entry.layer.isHidden = unrendered
        layout()
        // A plain popover leaves focus alone unless it has autofocus.
        if let target = presenter.carrying("autofocus").first(where: {
            contains(entry.popover, $0) && $0.props["autofocus"] == "true" && !$0.inert
                && !$0.disabled && !$0.isHiddenOrHasHiddenAncestor
        }) { window.makeFirstResponder(presenter.keyView(of: target)) }
        refresh()
    }
    /// Present `pop` as a painted top-layer entry once `prepareShow` has settled its stack.
    private func openPainted(_ pop: NodeView, kind: PopoverKind, stack: PopoverStack?,
                             source: NodeView?, invoker: NodeView?, run: UInt32?, unrendered: Bool,
                             spared: Bool = false, in window: NSWindow) {
        guard let presenter else { return }
        let entry = Entry(pop, kind: kind, stack: stack, source: source, invoker: invoker, previous: focusOwner(window), run: run, spared: spared)
        recordPresentation(of: pop)
        entry.order = presenter.dialogs.nextTopLayerOrder()
        entries.append(entry)
        presenter.popoverEvents.changed(pop, open: true)
        finishPainted(entry, unrendered: unrendered, in: window)
    }
    private func runEligible(_ run: UInt32, in source: NodeView, contextMenu: Bool, bubbled: Bool) -> Bool {
        guard let presenter, presenter.textHost(run) === source, let text = presenter.inlineText(run) else { return false }
        if !contextMenu, text.props["disabled"] == "true" { return false }
        if bubbled {
            var current = presenter.inlineText(run)
            while let r = current {
                if r.props["inert"] == "true" { return false }
                current = presenter.inlineText(r.parent)
            }
            return true
        }
        return !presenter.inlineInert(run)
    }
    private func showNow(_ pop: NodeView, from row: NodeView?, run: UInt32?, contextMenu: Bool, bubbled: Bool,
                         pressed: Bool, pickedOpener: NodeView? = nil) {
        // A row of a menu opens a popover that is no menu as the menu's own invoker would (LLP 1021's
        // menu rule): an open menu's, or the native menu's it was chosen from, which has closed by now.
        // A pressed row follows the rule in every `role="menu"` popover, a hint included, as on the web
        // (host/web/menu-rows.js). For a `source=`, which the web leaves to HTML, the rule stops at hints:
        // a hint shown from a row of an open menu shows from that row, and a button in an open hint stays
        // the source, so what it opens joins the hint's stack. A row picked from a native menu is hidden once
        // the menu has closed, and opens from the menu's invoker while its press dispatches (`pickedOpener`).
        let kind = pop.popoverKind
        let besideMenu = pop.props["accessibilityRole"] != "menu" && (pressed || kind != .hint)
        let picked = row.flatMap { hidden($0) ? pickedOpener : nil }
        var source = row, seen = Set<ObjectIdentifier>() // past any open submenu, to what opened the outermost menu
        let open = stacked()
        while besideMenu, let s = source, pressed || nearestOpenPopover(of: s, in: open)?.kind != .hint, let e = entries.last(where: { e in
                  (pressed || e.kind != .hint) && e.popover.props["accessibilityRole"] == "menu" && contains(e.popover, s)
              }), seen.insert(ObjectIdentifier(e)).inserted { source = e.source }
        if source === row, let picked { source = picked }
        let bubbled = bubbled && source.map { presenter?.dialogs.isBehindModal($0) == true } == true
        var anchorRun = source === row ? run : nil
        let anchorCard = isAnchorCard(pop, contextMenu: contextMenu)
        let programmaticAnchor = anchorCard && !pressed
        guard let presenter, let kind, !showsAsPopover(pop), !showsModally(pop), live(pop), source.map(live) ?? true,
              connected(pop), source.map(connected) ?? true, !pop.inert,
              pop.style["display"]?.string != "none", let page = presenter.viewport.window,
              programmaticAnchor
                ? (source.map { anchorSourceLive($0, run: anchorRun) } ?? true)
                : (source.map({ s in
                    !(bubbled ? s.authoredInert : s.inert) && !(contextMenu ? s.formDisabled : s.disabled) && sourceVisible(s)
                        && (anchorRun.map { runEligible($0, in: s, contextMenu: contextMenu, bubbled: bubbled) } ?? true)
                }) ?? true) else { return }
        for old in leaving where old.node === pop { dismiss(old, immediately: true) }
        guard let prepared = prepareShow(pop, kind: kind, source: source, allowHiddenSource: programmaticAnchor),
              live(pop), source.map(live) ?? true, connected(pop), source.map(connected) ?? true,
              !programmaticAnchor || (source.map { anchorSourceLive($0, run: anchorRun) } ?? true),
              pop.popoverKind == kind, !showsAsPopover(pop) else { return }
        // Its own show can hide its source (closing the popover that held it): as in HTML it stays open and
        // anchors to nothing then, and the source stays its invoker for the stacks. An unrelated blur hiding
        // the source spares nothing.
        let invoker = source
        if !programmaticAnchor, let s = source,
           !sourceVisible(s) || (anchorRun.map { presenter.textHost($0) !== s || presenter.inlineText($0) == nil } ?? false) {
            guard prepared.spared || prepared.stack == nil else { return }
            source = nil; anchorRun = nil
        }
        // After `prepareShow` has painted what was over a hint, which may have been its authored parent.
        let stack = prepared.stack, unrendered = rendersNothing(pop, in: stack)
        let window = paintWindow(pop, from: source) ?? page
        // A confirmation in the alert shape is the platform's alert, a sheet
        // on the window (LLP 1115.000 D7.6, AlertsMac.swift); a chooser is
        // the menu below. The alert keeps its place in its stack (`unentered`).
        if isConfirmation(pop) {
            if presenter.alerts.isOpen(pop) { return }
            if !unrendered, presenter.alerts.present(pop, from: source, popover: true, stack: stack, invoker: invoker, spared: prepared.spared) {
                return
            }
        }
        let entry = Entry(pop, kind: kind, stack: stack, source: source, invoker: invoker, previous: focusOwner(window),
                          run: anchorRun, bubbled: bubbled, spared: prepared.spared)
        if anchorCard { entry.anchorFlip = false }
        recordPresentation(of: pop)
        if let source, !unrendered {
            if !paintsMenus {
                if isConfirmation(pop) {
                    // Only a popover that may be the platform's menu becomes one (`platformMayDismiss`).
                    // A shape the menu cannot present is said, and stays painted.
                    if pop.platformMayDismiss, let owner = confirmation(of: pop, from: source, bubbled: entry.bubbled) {
                        entry.confirmation = owner; entry.menu = menu(of: owner)
                    }
                } else if isMenuShaped(pop) {
                    entry.menu = menu(of: pop, from: opens(source, pop) ? source : nil, opener: source, bubbled: entry.bubbled)
                }
            } else {
                entry.substitutesMenu = isConfirmation(pop)
                    ? (pop.platformMayDismiss && confirmation(of: pop, from: source, bubbled: entry.bubbled, quiet: true) != nil)
                    : isMenuShaped(pop)
            }
        }
        entry.order = presenter.dialogs.nextTopLayerOrder()
        entries.append(entry)
        // A menu's shape under the driver stays the painted menu it was.
        let windowed = wantsWindow(pop) && !unrendered
        presenter.popoverEvents.changed(pop, open: true)
        if let menu = entry.menu {
            // Leave native tracking until the click and its app batch finish.
            RunLoop.main.perform(inModes: [.common]) { [weak self, weak source, weak entry] in
                guard let self, let entry, entry.menu === menu, self.entries.contains(where: { $0 === entry }) else { return }
                guard let source, self.live(source), self.live(entry.popover), source.window === window,
                      !(entry.bubbled ? source.authoredInert : source.inert), !source.disabled,
                      entry.run.map({ self.runEligible($0, in: source, contextMenu: false, bubbled: entry.bubbled) }) ?? true,
                      !entry.bubbled || !entry.popover.inert, entry.confirmation.map(self.valid) ?? true
                else { self.close(entry.popover); return }
                entry.tracking = true
                // Escape or a click outside chose nothing. A chosen item has
                // only been recorded: it presses once AppKit's tracking of
                // `source` has unwound and the menu has closed.
                let requiresTarget = self.opens(source, entry.popover)
                self.track(menu, positioning: entry.focusedItem, at: self.popUpPoint(menu, entry.popover, in: source, run: entry.run), in: source, entry: entry, valid: {
                    self.invokes(source, entry.popover, requiringTarget: requiresTarget, bubbled: entry.bubbled)
                        && (entry.run.map { self.runEligible($0, in: source, contextMenu: false, bubbled: entry.bubbled) } ?? true)
                        && (entry.confirmation.map(self.valid) ?? true)
                }) {
                    let stillMenu = entry.menu === menu
                    entry.tracking = false
                    if stillMenu, self.entries.contains(where: { $0 === entry }) { self.close(entry.popover, cancelling: false) }
                }
                if let owner = entry.confirmation { DispatchQueue.main.async { owner.finished = true } }
            }
        } else if windowed, let source, present(entry, from: source, in: window) {
            refresh()
        } else {
            finishPainted(entry, unrendered: unrendered, in: window)
        }
    }
    /// LLP 1021 §5.1: a context menu, its popover's menu rows as an NSMenu
    /// popped up at the click, after the node's own `contextmenu` has run
    /// (both fire), on the next turn as a button menu's. Its preview row is
    /// not an item: a Mac's context menu has no preview. A popover that is
    /// not menu-shaped (D3), and every popover under the agent (D4), opens
    /// as a button's popover does, anchored to the node. `run` names a run
    /// of `source` whose own `contextPopover` it is (X77). `click` is the
    /// pointer's press that asked for it (`track`); a request from the
    /// keyboard has none, and its menu's top left is at `point`.
    func context(_ source: NodeView, at point: NSPoint, run: UInt32? = nil, click: NSEvent? = nil) {
        guard let name = contextPopover(source, run: run) else { return }
        // A list may renew the source for another item before this turn: then it asked for nothing.
        let incarnation = source.incarnation
        RunLoop.main.perform(inModes: [.common]) { [weak self, weak source] in
            guard let self, let presenter = self.presenter, let source, source.incarnation == incarnation,
                  self.live(source), self.contextPopover(source, run: run) == name,
                  !source.formDisabled, !source.inert, !self.hidden(source), presenter.hosts(source.window),
                  run.map({ !presenter.inlineInert($0) }) ?? true else { return }
            guard let pop = presenter.element(named: name), pop.props["popover"] != nil, !self.isConfirmation(pop) else {
                presenter.session?.log("context menu \(name) refused: no popover has that id")
                return
            }
            // An open auto or hint popover asked for from a node outside it closes and opens again from
            // that node, as a context menu opens at each request: only one above the front modal, as one
            // beneath it may hold that modal's dialog, which its closing would close.
            if self.dismissible.contains(where: { $0.popover === pop }), !self.containsThroughInvokers(pop, source) {
                self.close(pop, restoreFocus: false)
            }
            // As an NSMenu, one that is not menu-shaped would be closed by the
            // next batch's `sync` before it tracked, and nothing would open.
            if paintsMenus || !self.isMenuShaped(pop) { self.show(pop, from: source, run: run, contextMenu: true); return }
            // A new presentation only if it can open and has an item: it retires picks of the last.
            guard !self.showsAsPopover(pop), !self.showsModally(pop), self.connected(pop), !pop.inert,
                  pop.style["display"]?.string != "none",
                  pop.menuRowsThroughSections.contains(where: \.isButton), let kind = pop.popoverKind,
                  let page = presenter.viewport.window else { return }
            guard let prepared = self.prepareShow(pop, kind: kind, source: source),
                  self.live(pop), self.live(source), self.connected(pop), self.connected(source),
                  pop.popoverKind == kind, !self.showsAsPopover(pop) else { return }
            // One whose parent is hidden renders nothing, and one whose source is hidden has nowhere to pop up,
            // either perhaps its own show's doing: it is painted, as `showNow` paints it, its source its invoker.
            let unrendered = self.rendersNothing(pop, in: prepared.stack)
            let visible = self.sourceVisible(source)
            if unrendered || !visible {
                guard visible || prepared.spared || prepared.stack == nil else { return }
                self.openPainted(pop, kind: kind, stack: prepared.stack, source: visible ? source : nil, invoker: source,
                                 run: visible ? run : nil, unrendered: unrendered, spared: !visible && prepared.spared,
                                 in: self.paintWindow(pop, from: source) ?? page)
                return
            }
            self.recordPresentation(of: pop)
            let menu = self.contextMenu(of: pop, on: source)
            let entry = Entry(pop, kind: kind, stack: prepared.stack, source: source, invoker: source,
                              previous: source.window.flatMap(self.focusOwner), run: run)
            entry.menu = menu; entry.tracking = true
            entry.order = presenter.dialogs.nextTopLayerOrder()
            self.entries.append(entry)
            presenter.popoverEvents.changed(pop, open: true)
            self.track(menu, at: point, in: source, click: click, entry: entry, valid: {
                self.contextPopover(source, run: run) == name && !source.formDisabled && !source.inert && !self.hidden(source)
                    && (run.map { !presenter.inlineInert($0) } ?? true)
            }) {
                let stillMenu = entry.menu === menu
                entry.tracking = false
                if stillMenu, self.entries.contains(where: { $0 === entry }) { self.close(pop, cancelling: false) }
            }
        }
    }
    /// The popover `source`'s context menu shows, or its run `run`'s.
    private func contextPopover(_ source: NodeView, run: UInt32?) -> String? {
        guard let run else { return source.props["contextPopover"] }
        return presenter?.textHost(run) === source ? presenter?.inlineText(run)?.props["contextPopover"] : nil
    }
    /// Where a menu presenting `pop` pops up in `source`: its top-left, by
    /// the popover's `position-area` and margins as its painted box would
    /// sit, the menu's own size the box, clamped to the viewport (§5), or to
    /// the split's pane when `source` is in it. One whose author wrote `left`
    /// or `top` pops up at that viewport point, where AppKit keeps it on
    /// screen as it keeps a context menu (LLP 1021 D2).
    func popUpPoint(_ menu: NSMenu, _ pop: NodeView, in source: NodeView, run: UInt32? = nil) -> NSPoint {
        if let presenter, let at = PositionArea.inset(of: pop, viewport: presenter.clientSize) {
            return presenter.point(fromClient: at, in: source)
        }
        let column = presenter.map { $0.navigation.stackSplit.pane(holding: source) ?? $0.viewport }
        let bounds = column.map { source.convert($0.bounds, from: $0) } ?? .infinite
        return PositionArea.origin(PositionArea.of(pop), anchor: anchor(source, in: source, run: run), size: menu.size,
                                   margins: PositionArea.margins(of: pop), overflow: .platform, in: bounds)
    }
    /// Closes every popover stacked above `pop` (or nested under it in `.hint`), while `pop` is still open.
    func closeDependents(of pop: NodeView, restoreFocus: Bool) {
        let open = stacked()
        closeByIDs(PopoverStacks.closeDependents(of: pop.id, in: stackItems(open), nestedIn: { self.isNested($0, in: $1, open: open) }),
                   restoreFocus: restoreFocus)
    }
    /// A source a list renewed for another item (LLP 1078, RenewMac.swift):
    /// what it opened was the old item's, and closes as it would with the
    /// view, which it lets go of as the view's destroy would. Focus goes back
    /// where it was unless that was the row.
    func renewed(_ view: NodeView) {
        if let menu = itemMenu, menu.source === view, let pop = menu.shows { close(pop, restoreFocus: false) }
        if let alert = presenter?.alerts.presented, alert.source === view || alert.invoker === view, let node = alert.node { presenter?.alerts.close(node) }
        for entry in entries where entry.previous?.belongs(to: view) == true { entry.previous = nil }
        for entry in entries where entry.source === view || entry.invoker === view {
            entry.source = nil; entry.invoker = nil
            close(entry.popover, restoreFocus: entry.previous.map { !$0.isDescendant(of: view) } ?? true)
        }
    }
    func close(_ pop: NodeView, restoreFocus: Bool = true, cancelling: Bool = true) {
        closeDependents(of: pop, restoreFocus: restoreFocus)
        closeEntry(pop, restoreFocus: restoreFocus, cancelling: cancelling)
    }

    /// Close one entry and the modals it holds, leaving auto-stack policy to the caller.
    private func closeEntry(_ pop: NodeView, restoreFocus: Bool, cancelling: Bool = true, notifyDialogs: Bool = true) {
        presenter?.mouseChain.bubbledPress?.cancel(in: pop)
        if presenter?.alerts.close(pop, notify: notifyDialogs) == true { return }
        if let menu = itemMenu, menu.shows === pop {
            itemMenuClosed(menu)
            return menu.cancelTracking()
        }
        guard isOpen(pop) else { return }
        var waitsForSheet = false
        if let presenter {
            // The modal alert it holds. A popover's alert closes with what its stack closes (`unentered`).
            if let alert = presenter.alerts.presented, !alert.popover, let node = alert.node, containsThroughInvokers(pop, node) {
                alert.keyPopover = nil
                presenter.alerts.close(node, notify: notifyDialogs)
                waitsForSheet = presenter.alerts.presented === alert
            }
            // A presented dialog is out of the popover's views: its authored parent says where it is written.
            let held = presenter.dialogs.entries.filter { entry in entry.parent.map { containsThroughInvokers(pop, $0) } == true }
            // A reset tells the app of no close: not a held dialog's, nor that of a sheet standing on one.
            if !notifyDialogs, let lowest = held.first, let from = presenter.dialogs.entries.firstIndex(where: { $0 === lowest }) {
                for entry in presenter.dialogs.entries[from...] { entry.silent = true }
            }
            for entry in held.reversed() {
                presenter.dialogs.close(entry.dialog, restoreFocus: restoreFocus, notify: notifyDialogs)
                if entry.sheet != nil, presenter.dialogs.owns(entry.dialog) { waitsForSheet = true }
            }
        }
        // Nested closes can move focus and run blur handlers that mutate `entries`.
        guard let index = entries.firstIndex(where: { $0.popover === pop }) else { return }
        // AppKit's popover held the keyboard in its own window, and the
        // window under it kept its first responder: nothing to give back.
        let entry = entries[index], window = entry.native == nil ? (entry.layer.window ?? presenter?.viewport.window) : nil
        let hadFocus = window.flatMap(focusOwner).map { contains(pop, $0) } ?? false
        // Opened by VO-Space, which moves no focus, and closed with the focus
        // where it was: VoiceOver goes back to the trigger it pressed, as
        // from an `NSMenu` (`tellLanding`). AppKit's popover gives its own
        // window's focus back by itself.
        if !hadFocus, let window, let source = entry.source, let presenter, focusOwner(window) === entry.previous {
            presenter.landing.invoker = source
            presenter.landing.invokerFocus = entry.previous
            presenter.scheduleLanding()
        }
        entries.remove(at: index)
        if let native = entry.native { leaving.append(native) }
        presenter?.tellRegion(pop.id, nil, told: &entry.block)
        presenter?.popoverEvents.changed(pop, open: false)
        // Reset, unmount, a changed row: the menu ends and nothing it showed dispatches.
        if cancelling { entry.confirmation?.cancel() }
        entry.menu?.cancelTracking()
        pop.isHidden = pop.props["popover"] != nil || pop.style["display"]?.string == "none"
        // The focus is given back to the trigger, never left on the window
        // the hidden popover leaves; VoiceOver is sent to it after
        // (`tellLanding`, Accessibility.swift).
        if hadFocus, let window {
            let invoker = pop.isMenu ? entry.source.flatMap { source -> NSView? in
                guard live(source), !source.disabled, !source.inert,
                      let target = presenter?.keyView(of: source), target.acceptsFirstResponder,
                      !target.isHiddenOrHasHiddenAncestor, presenter?.dialogs.blocks(target) != true else { return nil }
                return target
            } : nil
            if restoreFocus, let previous = invoker ?? entry.previous, previous.window === window,
               !previous.isHiddenOrHasHiddenAncestor, presenter?.dialogs.blocks(previous) != true,
               !((previous as? NodeView)?.inert ?? false) {
                window.makeFirstResponder(previous)
                if previous === entry.previous, let range = entry.selection, let editor = window.firstResponder as? NSTextView { editor.setSelectedRange(range) }
            } else { window.makeFirstResponder(window === presenter?.viewport.window ? presenter?.viewport : window.contentView) }
        }
        if let native = entry.native {
            // Keep the native container until its sheet can return the dialog to its authored parent.
            if waitsForSheet {
                SheetTransitions.perform { [weak self] in self?.dismiss(native); self?.layout() }
            } else { dismiss(native); layout() }
            refresh()
        } else if entry.menu == nil {
            restore(entry)
            refresh()
        }
    }
    func reset() {
        while let last = entries.last { closeEntry(last.popover, restoreFocus: false, notifyDialogs: false) }
        for old in leaving { dismiss(old, immediately: true) }
        popovers.removeAll(); presentations.removeAll(); notedMenuShapes.removeAll()
        pointerDown = nil
        clearMenuInteraction()
    }

    /// End a tracked menu and discard the choices that wait their turn: a new modal or a reset supersedes them.
    private func clearMenuInteraction() {
        if let menu = itemMenu { itemMenuClosed(menu); menu.cancelTracking() }
        choosing.forEach { $0.cancel() }; choosing.removeAll()
        picking.forEach { $0.cancelled = true }; picking.removeAll()
        afterTracking.removeAll()
        escapeHeld = false
        invocationOwner = nil; dismissedByClick = nil; itemMenu = nil; pickedMenuRow = nil
    }
    func children(_ parent: NSView, _ wanted: [NodeView]) {
        for entry in entries {
            let index = wanted.firstIndex(where: { $0 === entry.popover })
            if (entry.parent === parent) != (index != nil) { close(entry.popover) }
            else if let index { entry.index = index }
        }
    }
    package func frame(_ node: NodeView, _ frame: NSRect) -> Bool {
        guard let entry = entries.first(where: { $0.popover === node && $0.menu == nil }) else { return false }
        // In AppKit's popover its box is the popover's content, whatever margins the block put before it.
        if entry.native != nil { let box = NSRect(origin: .zero, size: frame.size); if node.frame != box { node.frame = box }; return true }
        entry.frame = frame
        layout()
        return true
    }
    package func rejectActiveMenuProperties(in pop: NodeView) {
        for row in pop.menuRowsThroughSections where row.isButton {
            row.rejectNativeActiveProperties(on: "NSMenuItem")
        }
    }
    func sync() {
        guard let presenter else { return }
        for case let item as NSMenuToolbarItem in presenter.toolbar.items.values {
            if let source = (item.menu as? InvokerMenu)?.source, let pop = toolbarPopover(of: source) {
                rejectActiveMenuProperties(in: pop)
            }
        }
        for pop in presenter.carrying("popover") where pop.props["accessibilityRole"] == "menu" {
            rejectActiveMenuProperties(in: pop)
            noteMenuShape(pop, noted: &notedMenuShapes)
        }
        if let menu = itemMenu, !itemMenuValid(menu), let pop = menu.shows { close(pop, restoreFocus: false) }
        for entry in entries {
            guard entries.contains(where: { $0 === entry }) else { continue }
            let source = entry.source
            // Beneath the modal it holds, the modal alone makes it inert, and it stays.
            let belowModal = entry.order < presenter.dialogs.modalOrder
            guard (!entry.sourced || source != nil), source.map(live) ?? true, live(entry.popover), source.map(connected) ?? true, connected(entry.popover),
                  entry.anchorFlip != nil || entry.sourced || !entry.invoked || entry.invoker.map({ invokerHolds($0, spared: &entry.spared, stack: entry.stack) }) == true,
                  source.map({ presenter.hosts($0.window) }) ?? true, presenter.viewport.window != nil,
                  entry.kind == entry.popover.popoverKind, !(belowModal ? entry.popover.authoredInert : entry.popover.inert),
                  // A manual popover stays open when its parent or source hides, and a painted one in a stack
                  // while its parent hides (`rendersNothing`).
                  entry.menu == nil && entry.native == nil || !rendersNothing(entry.popover, in: entry.stack),
                  entry.popover.style["display"]?.string != "none",
                  entry.anchorFlip != nil
                    ? anchorEntrySourceLive(entry)
                    : (entry.stack == nil || (source.map { s in
                        sourceVisible(s) && (entry.run.map { presenter.textHost($0) === s && presenter.inlineText($0) != nil } ?? true)
                    } ?? true)),
                  entry.menu == nil || (entry.confirmation.map(valid) ?? isMenuShaped(entry.popover))
            else { close(entry.popover); continue }
            if entry.menu != nil { rejectActiveMenuProperties(in: entry.popover) }
            syncPresentation(entry)
            entry.native?.repoint()
        }
        revalidate()
        var changed = false
        let current = presenter.carrying("popover")
        for pop in popovers.values where live(pop) && pop.props["popover"] == nil {
            let hidden = pop.style["display"]?.string == "none" || pop.routeInert
                || (pop.props["semanticTag"] == "dialog" && !presenter.dialogs.owns(pop))
            if pop.isHidden != hidden { pop.isHidden = hidden; changed = true }
        }
        popovers = Dictionary(uniqueKeysWithValues: current.map { ($0.id, $0) })
        for pop in current {
            let hidden = (!owns(pop) && !presenter.dialogs.owns(pop)) || pop.style["display"]?.string == "none"
            if pop.isHidden != hidden { pop.isHidden = hidden; changed = true }
        }
        changed = syncUnrendered() || changed
        if changed { refresh() }
        layout()
    }
    /// Shared by the local event monitor and direct agent event delivery. No NSMenu tracks under an open hint
    /// (`paintMenu`), so the hint's Escape comes here.
    func key(_ event: NSEvent) -> Bool {
        guard event.keyCode == 53, let window = event.window, window !== presenter?.alerts.sheet,
              presenter?.hosts(window) == true else { return false }
        if escapeHeld {
            if event.type == .keyUp { escapeHeld = false }
            return true
        }
        // A sheet's window and a popover's hold this session's nodes alone.
        guard let presenter, window !== presenter.viewport.window || presenter.ownsPagePresentationKeys(in: window) else { return false }
        guard let target = topEscapeTarget,
              (window.firstResponder as? NSTextInputClient)?.hasMarkedText() != true else { return false }
        if event.type == .keyDown, !event.isARepeat {
            escapeHeld = true
            switch target {
            case .popover(let pop): close(pop)
            case .alert(let pop):
                if !presenter.alerts.key("Escape"), let pop, showsAsPopover(pop) { close(pop) }
            }
        }
        return true
    }
    /// HTML's popover light dismiss: a press outside closes the auto
    /// popovers above the one it began in, at its release, when it was
    /// released over the same one (the spec's "popover pointerdown target",
    /// https://html.spec.whatwg.org/multipage/popover.html#popover-light-dismiss).
    func pointer(_ event: NSEvent) {
        // An alert has no outside (LLP 1115.000 D13.4): no session window light-dismisses while its sheet is up.
        guard [.leftMouseDown, .leftMouseUp, .rightMouseDown, .rightMouseUp].contains(event.type),
              hasDismissiblePopover, presenter?.alerts.presented?.withdrawn != false,
              let window = event.window, window !== presenter?.alerts.sheet,
              presenter?.hosts(window) == true else { return }
        let target = clickedPopover(at: event.locationInWindow, in: window)
        if event.type == .leftMouseUp || event.type == .rightMouseUp { return release(event.buttonNumber, at: target) }
        pressCount += 1
        pointerDown = (event.buttonNumber, target.ancestor, target.manualKept, pressCount)
        guard target.hit else { return }
        settle(pressCount, button: event.buttonNumber, pressedAt: event.timestamp, in: window)
    }
    /// A view that tracks a press itself (NSTextView, a field editor,
    /// NSSearchField, an NSControl) takes the release from the queue in its
    /// own loop, in the event-tracking run loop mode, and no local monitor
    /// sees it. So the press is settled when the run loop is next in the
    /// default mode, after any such loop has ended. The application's
    /// current event is then the release only if nothing followed it: after
    /// a hand's press in a field or a text view, AppKit first sends the
    /// `mouseExited`/`mouseEntered` events of the tracking areas the view
    /// moved (measured with real input, macOS 27). The window server's
    /// record of the button says whether it was released after the press,
    /// and the pointer's position stands for the release's.
    private func settle(_ press: Int, button: Int, pressedAt at: TimeInterval, in window: NSWindow) {
        RunLoop.main.perform(inModes: [.default]) { [weak self, weak window] in
            guard let self, let window, self.pointerDown?.press == press else { return }
            if let taken = NSApp.currentEvent, taken.type == (button == 0 ? .leftMouseUp : .rightMouseUp),
               taken.window === window, taken.timestamp >= at {
                self.release(button, at: self.clickedPopover(at: taken.locationInWindow, in: window))
            } else if case let hand = Self.handRelease(button, window), hand.time >= at {
                self.release(button, at: self.clickedPopover(at: hand.point, in: window))
            } else if NSEvent.pressedMouseButtons & (1 << button) != 0 {
                // Still held, and no view tracking it: its release usually
                // comes through the monitor. Look again in a moment, in case a
                // loop takes it after all.
                RunLoop.main.add(Timer(timeInterval: 0.05, repeats: false) { [weak self, weak window] _ in
                    guard let self, let window else { return }
                    self.settle(press, button: button, pressedAt: at, in: window)
                }, forMode: .default)
            }
        }
    }
    /// When the window server last saw `button` released, on the clock of
    /// `NSEvent.timestamp`, and the pointer's position in `window` now. The
    /// window server records a hand's release and one posted as a device's
    /// (`CGEvent.post(tap: .cghidEventTap)`), never an event made in the
    /// application, as the driver's and the tests' are.
    static var handRelease: (_ button: Int, _ window: NSWindow) -> (time: TimeInterval, point: NSPoint) = { button, window in
        let type: CGEventType = button == 0 ? .leftMouseUp : .rightMouseUp
        return (ProcessInfo.processInfo.systemUptime - CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: type),
                window.mouseLocationOutsideOfEventStream)
    }
    private struct PointerHit {
        let ancestor: UInt32?
        let manualKept: Set<UInt32>
        let hit: Bool
    }
    private func release(_ button: Int, at target: PointerHit) {
        defer { pointerDown = nil }
        guard let down = pointerDown, down.button == button else { return }
        let closeManual = aboveModal.reversed().filter {
            $0.platformDismisses && !down.manualKept.contains($0.popover.id) && !target.manualKept.contains($0.popover.id)
        }.map(\.popover.id)
        if down.ancestor == target.ancestor {
            let open = stacked(aboveModalOnly: true)
            closeByIDs(PopoverStacks.hideAllUntil(target.ancestor, in: stackItems(open), nestedIn: { self.isNested($0, in: $1, open: open) }), restoreFocus: false)
        }
        if !closeManual.isEmpty { closeByIDs(closeManual, restoreFocus: false) }
    }
    private func clickedPopover(at point: NSPoint, in window: NSWindow) -> PointerHit {
        guard let content = window.contentView else { return PointerHit(ancestor: nil, manualKept: [], hit: false) }
        guard let hit = content.hitTest(content.superview?.convert(point, from: nil) ?? point) else {
            return PointerHit(ancestor: nil, manualKept: [], hit: false)
        }
        return topmostClickedPopover(from: hit)
    }
    /// HTML's `topmost clicked popover` (https://html.spec.whatwg.org/multipage/popover.html#topmost-clicked-popover):
    /// the higher-ranked of the nearest inclusive open stacked popover and the nearest eligible
    /// invoker targeting an open stacked popover (`.hint` above `.auto`, later opening order higher),
    /// plus any painted `manual` menu kept open by this hit.
    private func topmostClickedPopover(from hit: NSView) -> PointerHit {
        let open = Array(aboveModal)
        var clicked: Entry?, targeted: Entry?
        var manualKept = Set(open.filter { $0.platformDismisses && containsThroughInvokers($0.popover, hit) }.map(\.popover.id))
        let hasManual = open.contains { $0.platformDismisses }
        for view in ancestors(of: hit) {
            if clicked == nil, let entry = open.first(where: { $0.popover === view && $0.stack != nil }) { clicked = entry }
            if targeted == nil || hasManual, let node = view as? NodeView, !node.disabled, !node.inert,
               let target = popoverInvocation(node)?.target {
                if targeted == nil, let entry = open.first(where: { $0.popover === target && $0.stack != nil }) { targeted = entry }
                if let entry = open.first(where: { $0.popover === target && $0.platformDismisses }) { manualKept.insert(entry.popover.id) }
            }
            if clicked != nil && targeted != nil && !hasManual { break }
        }
        func rank(_ entry: Entry?) -> Int {
            guard let entry, let stack = entry.stack else { return -1 }
            let same = open.filter { $0.stack == stack }
            guard let index = same.firstIndex(where: { $0 === entry }) else { return -1 }
            return stack == .hint ? open.count + index : index
        }
        return PointerHit(ancestor: (rank(clicked) > rank(targeted) ? clicked : targeted)?.popover.id, manualKept: manualKept, hit: true)
    }
    var observation: [String: Any]? {
        entries.last.map { entry in
            var o: [String: Any] = ["popover": Int(entry.popover.id), "source": entry.source.map { Int($0.id) as Any } ?? NSNull(), "phase": "open"]
            if entry.native != nil { o["presentation"] = "NSPopover" }
            if let owner = entry.confirmation { o["kind"] = "confirmation"; o["actions"] = owner.actions.count }
            return o
        }
    }

    /// Whether `pop` is menu-shaped (`NodeView.menuShaped`, LLP 1021 D3) and may be
    /// an `NSMenu` (`PopoverKind.platformMayDismiss`, LLP 1021 D2).
    func isMenuShaped(_ pop: NodeView) -> Bool { pop.platformMayDismiss && pop.menuShaped }
    /// LLP 1021 §5, "Submenus": the popover `row` opens as a submenu, a
    /// menu-shaped one (D3) it shows or toggles (`Invocation`),
    /// not a confirmation, and not already on `path` (the popovers from the
    /// presented one down to `row`'s): a row that names one of those is an
    /// item, as one opening any other popover is. It is a menu
    /// (`role="menu"`): any other popover a row opens opens beside the
    /// menu's invoker (LLP 1021's menu rule, `show`).
    func submenu(of row: NodeView, path: [NodeView]) -> NodeView? {
        guard let invocation = popoverInvocation(row), invocation.opens else { return nil }
        let sub = invocation.target
        guard !isConfirmation(sub), !path.contains(where: { $0 === sub }), isMenuShaped(sub), sub.props["accessibilityRole"] == "menu" else { return nil }
        return sub
    }
    /// `pop`'s menu as `source`'s context menu: a chosen row's popover opens
    /// from the pressed node, its beside-written submenus included.
    func contextMenu(of pop: NodeView, on source: NodeView) -> NSMenu {
        menu(of: pop, opener: source)
    }
    /// `pop`'s button menu, opened from `source` (nil for a context menu,
    /// and when a test builds one with no invoker). `opener` is the node a
    /// picked row's popover opens from (`pick`, LLP 1021's menu rule).
    func menu(of pop: NodeView, from source: NodeView? = nil, opener: NodeView? = nil, bubbled: Bool = false, spared: Bool = false) -> NSMenu {
        let menu = items(of: pop, path: [], from: source, opener: opener ?? source, presentation: presentation(of: pop), once: Picked(), bubbled: bubbled, spared: spared)
        // The popover's leading text or authored label titles the menu ("Open
        // location in"). A submenu has none: the item that opens it names it. A
        // section that opens the menu is headed by its own title, as on iOS,
        // where UIKit draws no header over another.
        if let heading = pop.menuTitle, !heading.isEmpty, menu.items.first?.isSectionHeader != true {
            menu.insertItem(.sectionHeader(title: heading), at: 0)
        }
        return menu
    }
    private func menuItem(of row: NodeView, action: Selector?) -> NSMenuItem {
        row.rejectNativeActiveProperties(on: "NSMenuItem")
        let label = label(of: row)
        let item = AccessibleMenuItem(title: label.title, action: action, keyEquivalent: "")
        item.owner = row
        if #available(macOS 14.4, *) { item.subtitle = label.subtitle }
        else if let subtitle = label.subtitle { item.title = [label.title, subtitle].filter { !$0.isEmpty }.joined(separator: " — ") }
        return item
    }
    /// The menu of `pop`, reached through `path`'s openers (each row that
    /// opened the next popover): an item per button row, a separator per
    /// `hr`, a submenu per row that opens a menu-shaped popover, and a
    /// `role="group"` row's items set apart by separators, under a section
    /// header of its `aria-label` (the HIG's label for a run of items).
    private func items(of pop: NodeView, path: [Step], from source: NodeView?, opener: NodeView?, presentation: Int, once: Picked, bubbled: Bool, spared: Bool) -> NSMenu {
        let menu = NSMenu()
        menu.autoenablesItems = false
        let popovers = path.compactMap(\.parent) + [pop]
        func separate() { if let last = menu.items.last, !last.isSeparatorItem { menu.addItem(.separator()) } }
        func add(_ row: NodeView) {
            if row.props["semanticTag"] == "hr" { menu.addItem(.separator()); return }
            guard row.isButton else { return }
            // A link row its author hides (`display: none`) is no item
            if row.defaultLink != nil, row.style["display"]?.string == "none" { return }
            // Escape and outside clicks cancel NSMenu; a hide-only row adds no action, but a link row follows its link
            if !row.handlers.contains("press"), row.defaultLink == nil, presenter?.buttonPressListener(above: row) == nil, closes(row, pop) { return }
            if let sub = submenu(of: row, path: popovers) {
                let item = menuItem(of: row, action: nil)
                item.submenu = items(of: sub, path: path + [Step(row, in: pop)], from: source, opener: opener, presentation: presentation, once: once, bubbled: bubbled, spared: spared)
                item.isEnabled = !row.disabled && !row.inert && shown(row, in: popovers + [sub])
                item.image = image(of: row)
                menu.addItem(item)
                return
            }
            let item = menuItem(of: row, action: #selector(pick(_:)))
            item.target = self
            item.representedObject = Pick(row, in: pop, path: path, from: source, opener: opener, presentation: presentation,
                                          title: title(of: row), once: once, bubbled: bubbled, spared: spared)
            item.state = row.menuItemState
            // As a chooser's: a hidden or inert row is shown, never chosen.
            item.isEnabled = !row.disabled && !row.inert && shown(row, in: popovers)
            item.image = image(of: row)
            menu.addItem(item)
        }
        // A context menu's preview (§5.1) and a submenu authored inside its
        // parent are no rows (`menuRows`).
        var sectionEnded = false
        for row in pop.menuRows {
            if row.isMenuSection {
                let start = menu.numberOfItems
                separate()
                if let title = row.menuSectionTitle { menu.addItem(.sectionHeader(title: title)) }
                let header = menu.numberOfItems
                for inner in row.menuRows { add(inner) }
                // A section with no item shows nothing, not even its header.
                if menu.numberOfItems == header { while menu.numberOfItems > start { menu.removeItem(at: start) } } else { sectionEnded = true }
                continue
            }
            if sectionEnded, row.props["semanticTag"] != "hr" { separate() }
            sectionEnded = false
            add(row)
        }
        return menu
    }
    /// The native menu row whose press is being dispatched (`pick`), and the invoker or node its menu opened
    /// from: only that press opens from there, so a menu closed with nothing picked redirects nothing later
    /// (LLP 1021's menu rule).
    private var pickedMenuRow: (row: NodeView, opener: NodeView)?
    /// One menu's items share this, its submenus' too: the first item taken
    /// is its only one.
    private final class Picked { var taken = false }
    /// A row that opened a submenu, in the popover that holds it.
    private struct Step {
        weak var opener: NodeView?
        weak var parent: NodeView?
        package init(_ opener: NodeView, in parent: NodeView) { self.opener = opener; self.parent = parent }
    }
    /// An item's row as the menu showed it, in which presentation, opened
    /// from which invoker, through which submenus.
    private final class Pick: NSObject {
        weak var row: NodeView?
        weak var pop: NodeView?
        weak var source: NodeView?
        weak var opener: NodeView?
        let path: [Step]
        let invoked: Bool
        let bubbled: Bool
        var spared: Bool
        let presentation: Int
        let title: String
        let once: Picked
        var cancelled = false
        package init(_ row: NodeView, in pop: NodeView, path: [Step], from source: NodeView?, opener: NodeView?, presentation: Int, title: String, once: Picked, bubbled: Bool, spared: Bool) {
            self.row = row; self.pop = pop; self.path = path; self.source = source; self.opener = opener; invoked = source != nil
            self.bubbled = bubbled; self.spared = spared
            self.presentation = presentation; self.title = title; self.once = once
        }
    }
    /// Still the row the menu showed: live, in its popover, enabled, shown,
    /// under the same title (a reused id is not that row); each submenu's
    /// opener still in its popover, enabled and shown, opening the next;
    /// the invoker still opening the presented popover, which has not been
    /// presented again since.
    private func valid(_ pick: Pick) -> Bool {
        guard !pick.cancelled, let row = pick.row, let pop = pick.pop, live(row), live(pop),
              row.isDescendant(of: pop), row.isButton, !row.disabled, !row.inert,
              title(of: row) == pick.title else { return false }
        var popovers: [NodeView] = []
        for (i, step) in pick.path.enumerated() {
            let next = i + 1 < pick.path.count ? pick.path[i + 1].parent : pop
            guard let opener = step.opener, let parent = step.parent, let next, live(opener), live(parent),
                  opener.isDescendant(of: parent), opens(opener, next), submenu(of: opener, path: popovers + [parent]) === next,
                  !opener.disabled, !opener.inert else { return false }
            popovers.append(parent)
        }
        popovers.append(pop)
        guard let root = popovers.first, presentation(of: root) == pick.presentation,
              pick.path.allSatisfy({ $0.opener.map { shown($0, in: popovers) } ?? false }), shown(row, in: popovers) else { return false }
        guard pick.invoked else { return true }
        guard let source = pick.source else { return false }
        if pick.spared, live(source), sourceVisible(source) { pick.spared = false }
        return invokes(source, root, bubbled: pick.bubbled, spared: pick.spared)
    }
    /// An item picked: recorded now, its row pressed once `popUp` has
    /// returned and the menu closed, once, as a chooser's is (ChooserMac.swift):
    /// AppKit sends the action inside `popUp`, still tracking the menu in the
    /// invoker, and the press's batch may unmount that invoker.
    @objc private func pick(_ sender: NSMenuItem) {
        guard let pick = sender.representedObject as? Pick, !pick.once.taken else { return }
        pick.once.taken = true
        if pick.spared, let source = pick.source,
           (itemMenu.map { !$0.spared && $0.source === source } == true || (live(source) && sourceVisible(source))) {
            pick.spared = false
        }
        picking.append(pick)
        afterNativeTracking { [weak self, pick] in
            guard let self else { return }
            self.picking.removeAll { $0 === pick }
            guard self.valid(pick), let row = pick.row else { return }
            pick.cancelled = true
            let previous = self.pickedMenuRow
            self.pickedMenuRow = pick.opener.map { (row: row, opener: $0) }
            defer { self.pickedMenuRow = previous }
            self.presenter?.press(row.id, fromNativeMenu: true)
        }
    }
    /// Not hidden by the page — `node`'s or an ancestor's `display: none`
    /// or hiding — though `pop` is hidden in place while a menu presents it.
    func shown(_ node: NodeView, in pop: NodeView) -> Bool { shown(node, in: [pop]) }
    /// The same, `pops` (a menu and the submenus down to `node`) hidden in place.
    func shown(_ node: NodeView, in pops: [NodeView]) -> Bool {
        !sequence(first: node as NSView, next: { self.parent(of: $0) }).contains { view in
            (view as? NodeView)?.style["display"]?.string == "none" || (view.isHidden && !pops.contains { $0 === view })
        }
    }
    package func title(of v: NodeView) -> String {
        if v.kind == "text" {
            return v.isRenderedMenuContent ? v.paragraphSpec().runs.map(\.text).joined() : ""
        }
        // A native button's children are its face, not views.
        if v.isNativeButton {
            let face = v.face
            return [faceTitle(face, of: v), face?.subtitle].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " — ")
        }
        return contentTitle(of: v)
    }
}
#endif
