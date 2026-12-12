// @ref LLP 1115.002 D7.2 — a `dialog` that is not alert-shaped is a sheet.
// HTML's `dialog`, shown by `showModal()`, is a box its author laid out over
// an inert page. On the Mac that is a sheet: a window of its own, attached
// to the window it was opened in (`beginSheet`), which AppKit centres on it,
// dims it under and keeps it from taking a click. The dialog's own subtree
// moves into that window, as a painted one moved into the top layer, so its
// fields, their text and the app's state are the same ones; the kernel lays
// it out in a containing block that is a maximum on each axis (D8.2: as
// large as its content, at most the window's content area) and the sheet's
// window is given the size that comes back, which nothing reports by hand.
//
// What was measured first, in a sheet of a window really made key (macOS
// 27.0.1; `~/audits/exact2-no-tells-2026-10-11/mac-sheets/`):
// - A titled window (`[.titled]`, which AppKit makes 65 with its sheet bit)
//   is the key window while it is up and its parent stays main; it has no
//   title bar. A borderless one is never key: its keys go to the parent.
// - It arrives with its first text field holding the caret. Tab goes round
//   its fields and no further (Keyboard Navigation off: no button is a stop).
// - Escape and Command-period press the button whose key equivalent is
//   Escape; with none Escape does nothing and the sheet stays. Return in a
//   field ends its editing, sends its action, and is then handed to the
//   window's key equivalents; with the window or a button first responder it
//   presses the default button, which a key sheet draws in the accent.
// - A click on the parent does nothing and its close button is disabled.
//   A second sheet begun on a window that has one waits until the first has
//   gone, so what opens over a sheet (an alert, another dialog) is a sheet
//   on the sheet's own window.
// - AppKit keeps an attached sheet centred on its parent's frame when
//   either changes size, and puts no part of one above its parent's title
//   bar; it leaves no margin around a large one, so the maximum here is the
//   window's content area.
// - `beginSheet` and `endSheet` return after the sheet's animation, about a
//   quarter of a second each. Nothing makes the parent key again when its
//   sheet ends, so this does.
//
// `closedby` (HTML's, as D13.4 of LLP 1115.000 left it): unwritten, or
// `closerequest`, Escape and Command-period close it; `none`, nothing but
// its own buttons does; `any`, a click on the window behind it closes it
// too, which an AppKit sheet of its own never does. The focus on arrival is
// the author's `autofocus`, else the first stop, which is the field AppKit
// would pick. The page under it gives its focus up as its nodes become
// inert (HTML's modal, as under a painted dialog) and has it back, with a
// field's selection, when the sheet has gone.
//
// The driver's own chrome (`--chrome agent`) paints the dialog in the page
// as before (DialogsMac.swift); `--chrome platform` shows the sheet.
#if os(macOS)
import AppKit

/// @ref LLP 1115.002 D7.5 — AppKit's sheet calls, one at a time and outside
/// every batch. `beginSheet`, `endSheet` and an alert's `beginSheetModal`
/// each animate for about 270 ms before they return, and the window server
/// shows nothing of a window ordered in or out inside an open
/// `CATransaction` until it commits: begun in a batch's transaction a sheet
/// appears whole after the call, and ended there it vanishes whole. AppKit
/// turns the run loop inside each call, so a batch can land in it; what
/// that batch asks waits for the call to return.
package enum SheetTransitions {
    private enum State { case idle, draining, animating }
    private static var batches = 0
    private static var state = State.idle
    private static var waiting: [() -> Void] = []
    /// Inside a turn of `run`, between its calls: work asked here is part of that turn.
    static var isBetweenAnimations: Bool { batches == 0 && state == .draining }
    /// A batch is being applied or AppKit is inside a call: work asked now waits.
    static var defers: Bool { batches > 0 || state == .animating }

    /// A batch's own transaction (`Presenter.apply`), counted for every presenter on the main thread.
    static func batchBegan() {
        CATransaction.begin()
        batches += 1
    }

    static func batchEnded() {
        CATransaction.commit()
        batches -= 1
        drain()
    }

    /// `work` in its turn: now, or when the batches being applied have committed and the turns before it have ended.
    package static func run(_ work: @escaping () -> Void) {
        waiting.append(work)
        drain()
    }

    private static func drain() {
        guard batches == 0, state == .idle, !waiting.isEmpty else { return }
        state = .draining
        while !waiting.isEmpty { waiting.removeFirst()() }
        state = .idle
    }

    /// `work` as part of the turn that asks for it (a sheet ends what stands on it before it ends), else in a turn of its own.
    static func perform(_ work: @escaping () -> Void) {
        if isBetweenAnimations { work() } else { run(work) }
    }

    /// One of AppKit's three calls, made inside a turn: what is asked while it animates waits for the turn to end.
    static func animate(_ call: () -> Void) {
        assert(isBetweenAnimations)
        let before = state
        state = .animating
        defer { state = before }
        call()
    }
}

/// A sheet's window. Titled, which is what takes the keyboard.
package final class SheetWindow: ExactDrivenWindow {}

/// A dialog's sheet: its window, the view that holds the dialog's subtree,
/// and the window it is a sheet on. A modal route's sheet is the same, with
/// its own title row and buttons round that view (`RouteChrome`, D7.4).
package final class DialogSheet {
    package let window: SheetWindow
    let rootEdits = RootEdits()
    package let content = BlockView(frame: .zero)
    /// The rows round the content: a modal route's, or a dialog's whose
    /// header they show (LLP 1141.004 D6). Nil for any other dialog's.
    package let chrome: (any SheetChrome)?
    /// The page's window, or the sheet this one stands on.
    private(set) weak var over: NSWindow?
    var begun = false
    /// The author's `::backdrop` colour laid over the window it is a sheet
    /// on (LLP 1035.001 D11); nil where none is written, as AppKit lays none.
    private var dim: SheetDim?
    /// The content's size as layout last returned it.
    private var used = CGSize.zero
    private var frozen: NSImageView?
    init(over: NSWindow, size: CGSize, chrome: (any SheetChrome)? = nil) {
        self.over = over
        self.chrome = chrome
        window = SheetWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        // Light or dark as the window it belongs to, whoever set that.
        window.appearanceSource = over
        content.frame = NSRect(origin: .zero, size: size)
        if let chrome { chrome.hold(content); window.contentView = chrome } else { window.contentView = content }
    }
    /// The content's size, as layout returned it: the window's, with a
    /// route's rows round it.
    package func fit(_ size: CGSize) {
        guard size.width > 0, size.height > 0 else { return }
        used = size
        // A window's content is whole points: a fraction's is the next one up.
        var whole = chrome?.size(around: size) ?? size
        whole = CGSize(width: whole.width.rounded(.up), height: whole.height.rounded(.up))
        guard window.contentView?.frame.size != whole else { return }
        // AppKit keeps an attached sheet centred as its size changes.
        window.setContentSize(whole)
    }
    /// The rows round the content changed: the window is the same content and the new rows.
    package func refit() { fit(used) }

    /// A picture of what the sheet shows, over its content. Taken as the content's root is destroyed, its subtree
    /// still whole, or as a reset empties it: the sheet leaves showing what it showed.
    func freeze() {
        guard frozen == nil, content.bounds.width > 0, content.bounds.height > 0,
              let pixels = content.bitmapImageRepForCachingDisplay(in: content.bounds) else { return }
        content.cacheDisplay(in: content.bounds, to: pixels)
        let image = NSImage(size: content.bounds.size)
        image.addRepresentation(pixels)
        let view = NSImageView(frame: content.bounds)
        view.image = image
        view.imageScaling = .scaleNone
        view.autoresizingMask = [.width, .height]
        view.setAccessibilityElement(false)
        content.addSubview(view, positioned: .above, relativeTo: nil)
        frozen = view
    }

    package func thaw() { frozen?.removeFromSuperview(); frozen = nil }

    /// The dialog's `::backdrop` colour and filter over the window beneath,
    /// again after a batch. They come in and go with the sheet, over the
    /// quarter of a second AppKit's own animation takes, and at once under
    /// the agent's clock.
    func paintDim(_ color: NSColor?, filter: [BackdropOperation], shown: Bool) {
        let said = color != nil || !filter.isEmpty
        if said, shown, dim == nil, let under = over?.contentView {
            let view = SheetDim(frame: under.bounds)
            view.autoresizingMask = [.width, .height]
            view.wantsLayer = true
            view.alphaValue = 0
            under.addSubview(view)
            dim = view
        }
        guard let view = dim else { return }
        if said {
            view.layer?.backgroundColor = color?.cgColor
            view.filterBackdrop(filter)
        }
        let alpha: CGFloat = said && shown ? 1 : 0
        if alpha == 0 { dim = nil }
        let done = { if alpha == 0 { view.removeFromSuperview() } }
        if ExactEnv.agentFreezes { view.alphaValue = alpha; return done() }
        guard view.alphaValue != alpha else { return }
        NSAnimationContext.runAnimationGroup({ context in
            context.duration = 0.25
            view.animator().alphaValue = alpha
        }, completionHandler: done)
    }
}

/// A sheet's authored dim: drawn, never hit.
final class SheetDim: DialogDim {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

extension NodeView {
    private var groundIsTheWindows: Bool {
        guard case .object(let role)? = style["background_color"] else { return false }
        return role["sys"]?.string == "windowBackgroundColor"
    }

    /// @ref LLP 1095 D3 — the background role names the box's surface.
    /// A sheet supplies its root's ground. Nested authored grounds need
    /// their own material to cover content behind them; neither paints
    /// NSColor.windowBackgroundColor over AppKit's sheet material. An
    /// explicit material keeps its authored colour overlay.
    var standsOnSheetGround: Bool {
        window is SheetWindow && groundIsTheWindows && (!wrote("background_color") || props["backgroundMaterial"] == nil)
    }
    var standsOnPanelGround: Bool { panelRouteRoot && !wrote("background_color") }
    var needsSheetMaterial: Bool { standsOnSheetGround && wrote("background_color") && !(superview is BlockView) }

    private var hasGroupedCardFill: Bool {
        guard case .object(let colour)? = style["background_color"] else { return false }
        return colour["sys"]?.string == "exactGroupedCardColor"
    }

    /// The subtree moved into a sheet's window, or out of it: its boxes on
    /// the window's ground are painted again, on the ground they now have.
    package func sheetGroundChanged() {
        if groundIsTheWindows || hasGroupedCardFill { updateMaterial(); applyBoxLayer(); materialContent?.needsDisplay = true; needsDisplay = true }
        for child in structuralChildren { child.sheetGroundChanged() }
    }
}

extension NSView {
    /// Native containers move independently of the runner's transform rows.
    /// Read their presentation layers only while a native ancestor animates;
    /// an idle presentation copy may still hold the previous transaction.
    package func convertNativePresentation(_ rect: NSRect, from view: NSView) -> NSRect {
        func moving(_ view: NSView) -> CALayer? {
            guard !(view is NodeView), let layer = view.layer, layer.animationKeys()?.isEmpty == false else { return nil }
            return layer.presentation()
        }
        func toWindow(_ rect: NSRect, from view: NSView) -> NSRect {
            guard let parent = view.superview else { return view.convert(rect, to: nil) }
            let box = moving(view).map { $0.convert(rect, to: $0.superlayer) } ?? parent.convert(rect, from: view)
            return toWindow(box, from: parent)
        }
        func fromWindow(_ rect: NSRect, to view: NSView) -> NSRect {
            guard let parent = view.superview else { return view.convert(rect, from: nil) }
            let box = fromWindow(rect, to: parent)
            return moving(view).map { $0.convert(box, from: $0.superlayer) } ?? view.convert(box, from: parent)
        }
        var box = toWindow(rect, from: view)
        if let theirs = view.window, let mine = window, theirs !== mine { box = mine.convertFromScreen(theirs.convertToScreen(box)) }
        return fromWindow(box, to: self)
    }

    /// `rect` of `view` in this view's space, where a person sees it:
    /// through the screen when the two are in two windows (a sheet's or a
    /// popover's, and the page's).
    func convertAcross(_ rect: NSRect, from view: NSView) -> NSRect {
        guard let theirs = view.window, let mine = window, theirs !== mine else { return convert(rect, from: view) }
        return convert(mine.convertFromScreen(theirs.convertToScreen(view.convert(rect, to: nil))), from: nil)
    }
}

extension Presenter {
    /// Whether `window` holds this session's nodes: its view's window, the
    /// sheet of one of its dialogs or alerts, one of its popovers', or its
    /// popover route's.
    package func hosts(_ window: NSWindow?) -> Bool {
        guard let window else { return false }
        return window === viewport.window || window === alerts.sheet || dialogs.entries.contains { $0.sheet?.window === window }
            || menus.hosts(window) || window === navigation.popoverWindow
    }
    /// The window a new sheet goes on and the keyboard is in: the open
    /// dialog's sheet, else the page's.
    var frontWindow: NSWindow? { dialogs.entries.last?.sheet?.window ?? viewport.window }
    /// What holds the keyboard for this session: the first responder of the
    /// front-most of its windows in which something is focused (a popover's,
    /// the open dialog's sheet's), else the page's window's. A native
    /// module's editor is no node, and is what holds it all the same. A
    /// popover beneath the front modal holds none.
    var focusResponder: NSResponder? {
        let windows = menus.focusWindows + [frontWindow].compactMap { $0 }
        return windows.lazy.compactMap(\.firstResponder).first { !($0 is NSWindow) } ?? viewport.window?.firstResponder
    }
    /// The sheets on `window`, bottom to top: its own, the one on that, and so on.
    func sheets(on window: NSWindow?) -> [NSWindow] {
        Array(sequence(first: window?.attachedSheet, next: { $0?.attachedSheet }).prefix { $0 != nil }.compactMap { $0 })
    }

    /// The open popover and dialog frames, back to front in the viewport's
    /// coordinates, for the runner's hit tests and its `open` answer.
    /// Windowed presentations stand above the page's painted layers.
    /// Within each group the frames follow opening order. The runner uses
    /// the front modal's index to keep everything below it inert (LLP 1123 D2).
    package var openTopLayer: TopLayerGeometry {
        navigation.stackSplit.samplePlacement()
        var layers = menus.entries.filter { $0.menu == nil }.map { (order: $0.order, node: $0.popover) }
        layers += dialogs.entries.map { ($0.order, $0.dialog) }
        let alert = alerts.presented?.node
        if let alert, let presented = alerts.presented {
            layers.append((presented.order, alert))
        }
        func windowed(_ node: NodeView) -> Bool { node === alert || node.window !== viewport.window }
        layers.sort {
            let left = windowed($0.node), right = windowed($1.node)
            return left == right ? $0.order < $1.order : right
        }
        let clip = viewport.contentView
        // A dialog or popover in a window of its own is its block's root
        // (BlockHostMac.swift): reported by its block, which the root sits
        // in by its own frame (LLP 1123 D2); one in the page by its block
        // too, the viewport's (stage 14 B), or else its border box
        func shown(_ view: NodeView) -> CGRect {
            guard blocks.owns(view), let container = view.superview else { return clip.convertAcross(blocks.rects[view.id] ?? view.bounds, from: view) }
            let size = blocks.used[view.id] ?? container.bounds.size
            return clip.convertNativePresentation(CGRect(origin: .zero, size: size), from: container)
        }
        // A popover drawn nowhere (`MenuHost.rendersNothing`) stays open, and is neither hit nor seen: its box and
        // clip are empty, as a browser lays out none for it.
        let unrendered = Set(menus.entries.filter { $0.menu == nil && $0.native == nil && menus.rendersNothing($0.popover, in: $0.stack) }.map(\.popover.id))
        let frames: [TopLayerFrame] = layers.map {
            if $0.node === alert { return ($0.node.id, .zero, nil) }
            if unrendered.contains($0.node.id) { return ($0.node.id, .zero, .zero) }
            let rect = shown($0.node)
            return ($0.node.id, CGRect(x: rect.minX - clip.bounds.minX,
                                  y: rect.minY - clip.bounds.minY,
                                  width: rect.width, height: rect.height), nil)
        }
        // The front modal as a person sees it: an alert's sheet stands over a dialog painted in the page.
        let modalAlert = alerts.presented?.popover == false ? alert : nil
        let modal = layers.lastIndex { $0.node === modalAlert || dialogs.owns($0.node) }
        return (frames, modal, modal.map { layers[$0].node === modalAlert } == true ? nil : dialogs.backdrop)
    }
    package var openTopLayerFrames: [(UInt32, CGRect)] { openTopLayer.frames.map { ($0.0, $0.1) } }
}

extension DialogHost {
    /// A sheet's maximum: the content area of the window the page is in.
    var maximum: CGSize? {
        guard let window = presenter?.viewport.window else { return nil }
        return window.contentLayoutRect.size
    }

    /// Make `entry`'s sheet and move the dialog into it, laid out there.
    func prepare(_ entry: Entry, over front: NSWindow) {
        guard let presenter, maximum != nil else { return }
        preparingSheet = true
        defer { preparingSheet = false }
        // On top of whatever is attached already: AppKit holds a second
        // sheet on one window back until the first has gone.
        var over = front
        while let top = over.attachedSheet { over = top }
        // A dialog whose header the sheet's rows show has the rows a modal route's sheet has; one
        // that paints its own surface is the author's box, its header its own.
        let painted = entry.dialog.wrote("background_color") || entry.dialog.wrote("background_image")
        if !entry.route, !painted { entry.header = presenter.navigation.dialogSheetHeader(entry.dialog) }
        let rows = entry.route || entry.header != nil
        let sheet = DialogSheet(over: over, size: entry.frame.size, chrome: rows ? presenter.navigation.makeRouteChrome() : nil)
        sheet.rootEdits.presenter = presenter
        sheet.rootEdits.join(sheet.window)
        sheet.content.pointerTracking = { [weak presenter] in presenter?.trackPointer($0) }
        entry.sheet = sheet
        presenter.blocks.onDestroyed = { [weak self] node in
            self?.entries.first(where: { $0.dialog === node })?.sheet?.freeze()
        }
        if sheet.chrome != nil { presenter.navigation.adoptRouteSheet(entry, sheet) }
        guard let block = block(of: entry) else { return }
        presenter.blocks.show(entry.dialog, in: sheet.content, block: block) { [weak sheet] size in sheet?.fit(size) }
        entry.dialog.sheetGroundChanged()
        // A presenter with no session lays nothing out again: the dialog
        // keeps the box the page gave it, at the sheet's corner.
        if presenter.blocks.used[entry.dialog.id] == nil { entry.dialog.setFrameOrigin(.zero) }
    }

    /// Attach the sheet. AppKit returns when it has arrived; false when the
    /// dialog closed meanwhile.
    func begin(_ entry: Entry) -> Bool {
        guard let sheet = entry.sheet, let over = sheet.over, !sheet.begun else { return false }
        sheet.begun = true
        // The focus this host chose is the window's first, or AppKit picks
        // its own first key view as the sheet comes in.
        let focus = focusOwner(sheet.window)
        sheet.window.initialFirstResponder = focus
        sheet.paintDim(entry.dialog.backdropColor, filter: entry.dialog.backdropPartOperations, shown: true)
        SheetTransitions.animate { over.beginSheet(sheet.window) { _ in } }
        guard entries.contains(where: { $0 === entry }) else { return false }
        if let focus, focus.window === sheet.window, focusOwner(sheet.window) !== focus { sheet.window.makeFirstResponder(focus) }
        return true
    }

    func end(_ sheet: DialogSheet) {
        presenter?.clearHover(in: sheet.window)
        sheet.rootEdits.leave(sheet.window)
        sheet.paintDim(nil, filter: [], shown: false)
        if let over = sheet.over, over.sheets.contains(sheet.window) {
            SheetTransitions.animate { over.endSheet(sheet.window) }
        }
        sheet.window.orderOut(nil)
    }

    /// Return the dialog to its authored parent once the sheet has gone.
    func release(_ entry: Entry, from sheet: DialogSheet) {
        let dialog = entry.dialog
        if sheet.chrome != nil { presenter?.navigation.releaseRouteSheet(entry) }
        if live(dialog) { dialog.frame = entry.frame }
        presenter?.blocks.release(dialog)
        if live(dialog) { dialog.sheetGroundChanged() }
    }

    /// What stands on `window` goes before it does: an alert shown over it,
    /// and the dialogs opened over it.
    func clear(above window: NSWindow) {
        if presenter?.alerts.presented?.window === window { presenter?.alerts.reset() }
        while let child = entries.last(where: { $0.sheet?.over === window }) {
            closeNow(child.dialog, restoreFocus: false, notify: !child.silent)
        }
    }

    /// What stands on `dialog`'s sheet goes before it does: an alert shown
    /// over it, and the dialogs opened over it.
    func clear(above dialog: NodeView) {
        guard let window = entries.first(where: { $0.dialog === dialog })?.sheet?.window else { return }
        clear(above: window)
    }

    /// The window changed size: a sheet's maximum is its content area.
    func fitSheets() {
        guard let presenter else { return }
        for entry in entries where entry.sheet != nil && !entry.leaving { if let block = block(of: entry) { presenter.blocks.resize(entry.dialog, block) } }
    }

    /// A click on the window behind the open dialog's sheet. AppKit gives
    /// it to nothing; under `closedby="any"` it closes the dialog, when both
    /// halves of it were there. True when the click was the dialog's.
    func pointer(_ event: NSEvent) -> Bool {
        // Behind it: the page's window, or a sheet under this one. A popover
        // the dialog opened is in front of it, and no click there is outside.
        // An alert standing on this sheet has no outside dismissal.
        let alert = presenter?.alerts.presented
        guard let entry = entries.last, let sheet = entry.sheet,
              alert.map({ $0.window === sheet.window || $0.order > entry.order }) != true,
              event.type == .leftMouseDown || event.type == .leftMouseUp,
              let window = event.window,
              window === presenter?.viewport.window
                  || (window === alert?.alert.window && alert.map({ $0.order < entry.order }) == true)
                  || entries.dropLast().contains(where: { $0.sheet?.window === window }),
              dismissalOwner(of: entry.dialog).props["closedby"] == "any" else { downBehind = false; return false }
        if event.type == .leftMouseDown { downBehind = true; return true }
        let closes = downBehind
        downBehind = false
        if closes { outside() }
        return true
    }
}
#endif
