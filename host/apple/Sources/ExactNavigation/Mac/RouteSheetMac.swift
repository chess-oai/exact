// @ref LLP 1115.002 D7.4 — a modal route is a sheet. A route presented
// modally (`navigationPresentation="modal"`) over the route beneath it is,
// in a hand-built Mac app, a sheet attached to the window: a window of its
// own that AppKit centres on its parent, dims it under and keeps it from
// taking a click. It is the sheet a `dialog` is (SheetsMac.swift) and is
// kept by the same host, as an entry whose node is the route: the route's
// own subtree moves into the sheet's window, so its fields, their text, the
// focus and every test id are the authored ones, and the kernel lays it out
// in a containing block (D8.2) whose used size is the sheet's.
//
// **Its size.** The block fits automatic axes under the content area of
// the page's window, less this sheet's own rows. Authored dimensions and
// CSS min/max constraints remain the kernel's: a sheet can overhang its
// parent, and percentages keep that parent area as their basis. AppKit
// places the sheet, so the route's `inset` is not read. Ordinary dialogs
// retain their separate AtMost policy.
//
// **Its header**, read by the shared rule (`HeaderRule`), is laid out as
// SwiftUI lays a sheet's out (measured on macOS 27.0.1,
// `~/audits/exact2-no-tells-2026-10-11/mac-structure/png/sheet-swiftui-new-book.png`):
// the heading is a title row at the top, 48 points with a hairline under
// it, and the two actions the rule can identify are AppKit's push buttons
// in a row at the bottom right, 64 points under a hairline: the one that
// cancels (the stack's Back control, `navigationBack`) first, then the one
// that confirms (the header's one prominent, non-destructive button), which
// is the sheet's default button and answers Return. Each presses its
// authored button. What they stand for is hidden in the page and its box is
// the platform's (`HostCovers`, D8.1): the whole header when it shows
// nothing else, else the heading and the two buttons, and anything else the
// header holds (a search field, a menu's button, a third action) stays in
// it, where the author put it, at the top of the sheet's content.
//
// **Kept painted, whole.** A header whose heading cannot be taken out of it
// (it is inside a pressable) keeps the route painted in the window as
// before, on its ground (`ModalGround`), and the session's log says why. So
// does the driver's own chrome (`--chrome agent`), a route with no window to
// attach to, and a route whose header cannot be projected.
//
// **What dismisses it** is the route's `closedby`, as a dialog's: unwritten
// or `closerequest`, Escape and Command-period; `none`, only its own buttons
// and the app; `any`, a click on the window behind it too. The dismissal is
// the stack's way back (BackMac.swift: its Back control pressed, else the
// root's `navigate`, else the router's `back`), so the app decides, and the
// sheet leaves when the route is no longer the one shown.
#if os(macOS)
import AppKit
import ExactKit

/// What a sheet shows of a modal route's header.
struct SheetHeader: SheetHeading {
    /// Its heading: none for a header of buttons alone, whose title row is empty.
    let header: NodeView, heading: NodeView?
    /// The heading's words: the sheet's title row.
    package let title: String
    /// The one that cancels, and the one that confirms.
    let cancel: NodeView?, confirm: NodeView?
    /// The header shows nothing else: its whole box is the platform's.
    let whole: Bool

    /// The header's nodes the sheet's own rows stand for.
    var stoodFor: [NodeView] { whole ? [header] : [heading, cancel, confirm].compactMap { $0 } }

    enum Read {
        /// No header the sheet's rows could be made from: the route is its content.
        case none
        /// A header the sheet cannot take its title out of, and why: the route stays painted.
        case kept(String)
        case shown(SheetHeader)
    }

    /// The styles AppKit draws as its accent push button (`buttonStyles`' macOS column).
    private static let prominent: Set<String> = ["filled", "bordered-prominent", "prominent-glass", "prominent-clear-glass"]

    /// The words on a button: its title, else its name (a close symbol's `aria-label`).
    /// `unshown`: a stack's Back control that `visibility` hides still gives its authored words,
    /// or `"Cancel"` where it has neither words nor `aria-label`.
    static func words(of button: NodeView, unshown: Bool = false) -> String {
        let shown = button.isNativeButton ? button.face?.title ?? "" : button.drawnContent
        let named = shown.isEmpty ? button.authoredLabel ?? "" : shown
        guard named.isEmpty, unshown else { return named }
        let hidden = button.childNodes.map(\.unshownContent).filter { !$0.isEmpty }.joined(separator: " ")
        return hidden.isEmpty ? "Cancel" : hidden
    }

    /// `route`'s header as its sheet shows it. `back` names the stack's Back control.
    static func read(route: NodeView, back: String?) -> Read {
        read(route, back: back) { rule, button in back.flatMap { name in rule.items.first { $0.props["id"] == name && button($0, true) } } }
    }

    /// `dialog`'s header as its sheet shows it, where it is one (LLP 1141.004
    /// D6): the one that cancels is the button that closes the dialog
    /// (`command="close"`).
    static func read(dialog: NodeView) -> SheetHeader? {
        let shown = read(dialog, back: nil) { rule, button in
            rule.items.first { item in
                guard button(item, false), let invocation = item.presenter?.invocation(of: item) else { return false }
                return invocation.action == .close && invocation.target === dialog
            }
        }
        guard case .shown(let header) = shown else { return nil }
        return header
    }

    private static func read(_ node: NodeView, back: String?, cancel: (HeaderRule, (NodeView, Bool) -> Bool) -> NodeView?) -> Read {
        // The sheet's row stands for the stack's Back control even when CSS hides the authored button.
        guard let rule = HeaderRule(route: node, back: back, backIsPlatforms: true, projected: true) else { return .none }
        if let tap = rule.tap { return .kept("its heading is inside a pressable (#\(tap.id)), and a sheet's title is not pressed") }
        let children = { (node: NodeView) in node.childNodes }
        // A push button says words and presses: one that opens a menu, shows no word or is not shown is not one.
        let button = { (node: NodeView, isBack: Bool) in
            node.pressable && node.presenter?.invocation(of: node).map({ $0.opens && $0.target.props["popover"] != nil }) != true
                && node.style["display"]?.string != "none" && !words(of: node, unshown: isBack && node.cssVisibilityHidden).isEmpty
        }
        let cancel = cancel(rule, button)
        let accented = rule.items.filter { $0 !== cancel && prominent.contains($0.face?.style ?? "") && $0.props["destructive"] != "true" }
        let confirm = accented.count == 1 && button(accented[0], false) ? accented[0] : nil
        // An unseen button shows nothing, so the rows stand for a header that holds one; one its author keeps
        // (`appearance: none`, LLP 1075.003 §9.10) stays in the page with its box.
        let unseen = Set(rule.unseen.filter { !($0.wrote("appearance") && $0.style["appearance"]?.string == "none") }.map(ObjectIdentifier.init))
        func others(in node: NodeView) -> Bool {
            children(node).contains { child in
                if child.style["display"]?.string == "none" || child === rule.heading || child === cancel || child === confirm
                    || unseen.contains(ObjectIdentifier(child)) { return false }
                // A box that only groups shows nothing itself; what it holds decides.
                let groups = child.kind == "view" && !child.pressable && child.props["popover"] == nil && child.props["semanticTag"] != "dialog"
                return !groups || others(in: child)
            }
        }
        return .shown(SheetHeader(header: rule.header, heading: rule.heading, title: rule.heading?.drawnContent ?? "",
                                  cancel: cancel, confirm: confirm, whole: !others(in: rule.header)))
    }
}

/// A line between a sheet's row and its content, as SwiftUI's sheet draws
/// the two (measured): under the title row a shadow, black at a tenth and
/// then at a twenty-fifth, in light and dark alike; over the buttons the
/// separator's colour.
final class RouteChromeLine: NSView {
    private let soft: Bool
    init(soft: Bool) { self.soft = soft; super.init(frame: .zero) }
    required init?(coder: NSCoder) { nil }
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func draw(_ dirtyRect: NSRect) {
        guard soft else { NSColor.separatorColor.setFill(); return bounds.fill(using: .sourceOver) }
        for (row, alpha) in [0.1, 0.04].enumerated() {
            NSColor.black.withAlphaComponent(alpha).setFill()
            NSRect(x: 0, y: CGFloat(row), width: bounds.width, height: 1).fill(using: .sourceOver)
        }
    }
}

/// A sheet button's cell: exposes the spoken label when it differs from the drawn title.
private final class RouteChromeButtonCell: NSButtonCell {
    override func accessibilityAttributeValue(_ attribute: NSAccessibility.Attribute) -> Any? {
        if let button = controlView as? RouteChromeButton,
           let spoken = button.spokenLabel, spoken != button.title,
           attribute == .title || attribute == .description {
            return spoken
        }
        return super.accessibilityAttributeValue(attribute)
    }
}

/// A sheet's own push button. It is a Tab stop as Keyboard Navigation has
/// an `NSButton`, by the setting the session reads (a drive's or a test's
/// stands in for the person's, KeyViewLoopMac.swift).
final class RouteChromeButton: NSButton, InspectionOwned {
    override class var cellClass: AnyClass? { get { RouteChromeButtonCell.self } set {} }
    var spokenLabel: String?
    var inspectionViewId: UInt32? { tag > 0 ? UInt32(exactly: tag) : nil }
    override var acceptsFirstResponder: Bool { KeyboardNavigation.on && isEnabled }
    override var canBecomeKeyView: Bool { acceptsFirstResponder && !isHiddenOrHasHiddenAncestor }
    override func accessibilityTitle() -> String? {
        if let spokenLabel, spokenLabel != title { return spokenLabel }
        return super.accessibilityTitle()
    }
}

/// The title row's label, which shows the heading the sheet takes out of its header: the heading's element
/// (LLP 1080.002 D5), as each push button is its authored button's. Its name is the heading's, read when asked, so
/// it follows a batch that changed only the text the heading is labelled by (`aria-labelledby`). AppKit exposes the
/// label's cell, and serves it this typed label.
final class RouteChromeTitle: NSTextField, InspectionOwned {
    weak var heading: NodeView?
    var inspectionViewId: UInt32? { heading?.id }
    override func isAccessibilityElement() -> Bool {
        heading.map { !$0.accessibleName.isEmpty } ?? super.isAccessibilityElement()
    }
    override func accessibilityLabel() -> String? { heading?.accessibleName ?? super.accessibilityLabel() }
    override func accessibilityValue() -> String? { heading?.accessibleName ?? super.accessibilityValue() }
}

/// A modal route's sheet, as its window's content: the title row, the
/// route's own content, and the row of buttons, in SwiftUI's measures.
final class RouteChrome: NSView, SheetChrome {
    private(set) weak var content: BlockView?
    package let title = RouteChromeTitle(labelWithString: "")
    let back = RouteChromeButton(title: "Back", target: nil, action: nil)
    var onBack: (() -> Void)?
    let cancel: NSButton = RouteChromeButton(title: "", target: nil, action: nil), confirm: NSButton = RouteChromeButton(title: "", target: nil, action: nil)
    /// The buttons Tab reaches after the route's own stops, with Keyboard Navigation on.
    var stops: [NSView] { KeyboardNavigation.on ? (buttons + (back.isHidden ? [] : [back])).filter(\.isEnabled) : [] }
    /// Whether `view` is one of the rows' own views: the sheet's, as the route in it is.
    func owns(_ view: NSView) -> Bool { view === back || view === cancel || view === confirm || view === title }
    private let above = RouteChromeLine(soft: true), below = RouteChromeLine(soft: false)
    /// A row's press: the authored button's id.
    var onPress: ((UInt32) -> Void)?

    /// The title row and the button row, each with a line on its content's side; a button's inset from the
    /// sheet's edges and from its neighbour; and the title's label, its words' ink starting 49 points in on a
    /// baseline 30 points down.
    static let titleRow: CGFloat = 48, buttonRow: CGFloat = 64, edge: CGFloat = 20, gap: CGFloat = 8, titleStart: CGFloat = 46, titleBaseline: CGFloat = 30
    /// The title's font where its heading's author wrote none.
    static let titleFont = NSFont.boldSystemFont(ofSize: NSFont.systemFontSize)

    init() {
        super.init(frame: .zero)
        title.font = Self.titleFont
        title.lineBreakMode = .byTruncatingTail
        title.setAccessibilityRole(.staticText)
        for button in [cancel, confirm] {
            button.bezelStyle = .push
            button.target = self
            button.action = #selector(pressed(_:))
        }
        back.bezelStyle = .accessoryBarAction
        back.image = NSImage(systemSymbolName: "chevron.left", accessibilityDescription: nil)
        back.imagePosition = .imageLeading
        back.target = self
        back.action = #selector(wentBack)
        confirm.keyEquivalent = "\r"
        for view in [title, above, below, cancel, confirm, back] as [NSView] { view.isHidden = true; addSubview(view) }
    }
    required init?(coder: NSCoder) { nil }
    override var isFlipped: Bool { true }

    func hold(_ content: BlockView) {
        self.content = content
        addSubview(content, positioned: .below, relativeTo: nil)
    }

    private var top: CGFloat { title.isHidden && back.isHidden ? 0 : Self.titleRow + 1 }
    private var bottom: CGFloat { cancel.isHidden && confirm.isHidden ? 0 : Self.buttonRow + 1 }
    /// The height the rows take beside the content.
    var rows: CGFloat { top + bottom }
    private var buttons: [NSButton] { [cancel, confirm].filter { !$0.isHidden } }
    /// One width for the buttons, the wider one's, as SwiftUI gives a sheet's two actions.
    private var buttonSize: CGSize {
        let sizes = buttons.map { $0.alignmentRect(forFrame: NSRect(origin: .zero, size: $0.fittingSize)).size }
        return CGSize(width: sizes.map(\.width).max() ?? 0, height: sizes.map(\.height).max() ?? 0)
    }
    /// The sheet's size round a content of `size`: never narrower than its buttons.
    func size(around size: CGSize) -> CGSize {
        let count = CGFloat(buttons.count)
        let needed = count == 0 ? 0 : 2 * Self.edge + count * buttonSize.width + (count - 1) * Self.gap
        return CGSize(width: max(size.width, needed), height: size.height + rows)
    }

    /// What the rows show now; true when a row came or went, so the sheet's size is another.
    func show(title words: String?, font: NSFont, back offered: Bool, cancel: (String, UInt32, Bool)?, confirm: (String, UInt32, Bool)?, escapes: Bool) -> Bool {
        let before = rows
        back.isHidden = !offered
        title.isHidden = (words ?? "").isEmpty
        above.isHidden = top == 0
        if let words, title.stringValue != words { title.stringValue = words }
        if title.font != font { title.font = font }
        for (button, said) in [(self.cancel, cancel), (self.confirm, confirm)] {
            button.isHidden = said == nil
            guard let (words, id, enabled) = said else { continue }
            if button.title != words { button.title = words }
            button.tag = Int(id)
            if button.isEnabled != enabled { button.isEnabled = enabled }
        }
        // Escape and Command-period are the cancel's, as an AppKit sheet's, unless the route refuses them.
        let escape = escapes ? "\u{1b}" : ""
        if self.cancel.keyEquivalent != escape { self.cancel.keyEquivalent = escape }
        below.isHidden = buttons.isEmpty
        needsLayout = true
        return rows != before
    }

    override func layout() {
        super.layout()
        let size = bounds.size
        if top > 0 {
            back.sizeToFit()
            back.frame.origin = NSPoint(x: Self.edge, y: (Self.titleRow - back.frame.height) / 2)
            let fit = title.fittingSize, x = back.isHidden ? Self.titleStart : back.frame.maxX + Self.gap
            title.frame = NSRect(x: x, y: (Self.titleBaseline - title.firstBaselineOffsetFromTop).rounded(), width: max(0, min(fit.width, size.width - x - Self.edge)), height: fit.height)
            // Its second row falls on the content's first, as the reference's shadow does.
            above.frame = NSRect(x: 0, y: Self.titleRow, width: size.width, height: 2)
        }
        content?.frame = NSRect(x: 0, y: top, width: size.width, height: max(0, size.height - rows))
        guard !buttons.isEmpty else { return }
        below.frame = NSRect(x: 0, y: size.height - bottom, width: size.width, height: 1)
        let each = buttonSize
        var right = size.width - Self.edge
        // From the trailing edge: the one that confirms, then the one that cancels before it.
        for button in buttons.reversed() {
            let rect = NSRect(x: right - each.width, y: size.height - Self.buttonRow + ((Self.buttonRow - each.height) / 2).rounded(), width: each.width, height: each.height)
            button.frame = button.frame(forAlignmentRect: rect)
            right = rect.minX - Self.gap
        }
    }

    @objc private func wentBack() { onBack?() }

    @objc private func pressed(_ sender: NSButton) { onPress?(UInt32(sender.tag)) }
}

extension NavigationHost {
    /// The modal routes of a stack that are sheets, bottom to top, with what
    /// each sheet shows of its header: the modal routes at the top of the
    /// selected prefix, each standing over the route before it, from the
    /// lowest one above every route that stays painted. `routes[selected]`
    /// is the route the root shows; `concerned`: the batch can have changed
    /// a header, else what was read before stands.
    func sheetRoutes(_ routes: [NodeView], selected: Int, root: NodeView, concerned: Bool) -> [(base: NodeView, route: NodeView, header: SheetHeader?)] {
        guard !presenter.dialogs.painted, presenter.viewport.window != nil, routes.indices.contains(selected) else { return [] }
        var found: [(base: NodeView, route: NodeView, header: SheetHeader?)] = []
        let back = NavigationBack.name(root.props["navigationBack"])
        let prefix = Array(routes.prefix(selected + 1))
        let segments = NavigationRules.segments(presentations: prefix.map { $0.props["navigationPresentation"] })
        for segment in segments.reversed() where !segment.isEmpty {
            let base = routes[segment.lowerBound], route = routes[segment.upperBound - 1]
            guard segment.lowerBound > 0, NavigationRules.sheetLike(base.props["navigationPresentation"]) else { break }
            if !concerned, keptSheets[route.id] != nil { return found }
            if !concerned, let known = sheets.first(where: { $0.route === route }) { found.insert(known, at: 0) } else {
                switch SheetHeader.read(route: route, back: back) {
                case .none: found.insert((base, route, nil), at: 0)
                case .shown(let header): found.insert((base, route, header), at: 0)
                case .kept(let why):
                    if keptSheets[route.id] != why { keptSheets[route.id] = why; presenter.session?.log("route sheet: route #\(route.id) stays painted in the window: \(why)") }
                    return found
                }
            }
            keptSheets[route.id] = nil
        }
        return found
    }
}

extension DialogHost {

    /// @ref LLP 1115.002 D7.5 — once a batch has committed: a sheet whose modal route navigation no longer
    /// shows leaves, the top first, and a route that needs a new sheet asks for one (`arrive`). `asArrival`:
    /// the session is idle, and that sheet is made and begun.
    func syncRoutes(asArrival: Bool = false) {
        guard let presenter else { return }
        // A batch that lands while a sheet arrives or leaves is read when it has.
        if routeSync.running { routeSync.again = true; return }
        routeSync.running = true
        defer { routeSync.running = false }
        var arrived = false
        repeat {
            routeSync.again = false
            var left = false
            for entry in entries.reversed() where entry.route && !entry.leaving {
                if presenter.isLeaving(entry.routeBase ?? entry.dialog) || presenter.isLeaving(entry.dialog) { continue }
                let wanted = presenter.navigationHost.sheets.contains { $0.base === entry.routeBase }
                if !wanted || !live(entry.routeBase ?? entry.dialog) { close(entry.dialog); left = true }
            }
            // The routes that left are navigation's to hide again, and those under them its to show.
            if left { presenter.navigationHost.resync() }
            // A header is read again only by a batch that can have changed it.
            let read = presenter.navigationHost.sheetsRead
            presenter.navigationHost.sheetsRead = false
            for wanted in presenter.navigationHost.sheets {
                guard presenter.navigationHost.sheets.contains(where: { $0.base === wanted.base && $0.route === wanted.route }) else { break }
                if let entry = entries.first(where: { $0.route && $0.routeBase === wanted.base }) {
                    if entry.leaving { continue }
                    if presenter.isLeaving(entry.routeBase ?? entry.dialog) || presenter.isLeaving(entry.dialog) { continue }
                    if entry.dialog !== wanted.route { replace(entry, with: wanted.route, header: wanted.header) }
                    else if read { project(entry, wanted.header) }
                    continue
                }
                guard live(wanted.route), let page = presenter.viewport.window else { continue }
                // One new sheet a turn: the next keeps its place among what was asked meanwhile.
                guard asArrival, !arrived, presenter.session?.isIdle != false else { routesArrive(); break }
                arrived = true
                let front = window ?? page
                let entry = Entry(wanted.route, previous: focusOwner(front), route: true)
                entry.routeBase = wanted.base
                entry.header = wanted.header
                // Still a sheet over this base: a route pushed inside it meanwhile replaces this one once it is up.
                present(entry, over: front) { [weak presenter] in presenter?.navigationHost.sheets.contains { $0.base === wanted.base } == true }
            }
        } while routeSync.again
    }

    /// A modal route needs a new sheet: asked for once, it is made when the session is idle.
    func routesArrive() {
        guard !routeArrivalPending else { return }
        routeArrivalPending = true
        arrive { [weak self] in
            guard let self else { return }
            routeArrivalPending = false
            syncRoutes(asArrival: true)
        }
    }

    private func replace(_ entry: Entry, with route: NodeView, header: SheetHeader?) {
        guard let presenter, let sheet = entry.sheet else { return }
        sheet.window.makeFirstResponder(nil)
        sheet.thaw()
        let previous = entry.dialog
        release(entry)
        presenter.blocks.release(previous)
        previous.sheetGroundChanged()
        entry.dialog = route
        entry.frame = route.frame
        project(entry, header, fits: false)
        if let block = block(of: entry) {
            presenter.blocks.show(route, in: sheet.content, block: block) { [weak sheet] in sheet?.fit($0) }
        }
        route.isHidden = false
        route.sheetGroundChanged()
        presenter.navigationHost.resync()
        refreshInputGates()
        presenter.syncKeyViewLoop()
        enterFocus()
    }

    /// The sheet's window was made for `entry`: its rows press the authored buttons.
    func adopt(_ entry: Entry, _ sheet: DialogSheet) {
        sheet.routeChrome?.onPress = { [weak self, weak entry] id in
            guard let self, let entry, self.entries.contains(where: { $0 === entry }),
                  let node = self.presenter?.views[id], node === entry.header?.cancel || node === entry.header?.confirm else { return }
            self.presenter?.press(id, fromNativeMenu: true)
        }
        project(entry, entry.header as? SheetHeader, fits: false)
    }

    /// What `entry`'s sheet shows of its route's header now: the rows, the
    /// header's nodes they stand for hidden, and those boxes the platform's.
    func project(_ entry: Entry, _ header: SheetHeader?, fits: Bool = true) {
        guard let presenter, let sheet = entry.sheet, let chrome = sheet.routeChrome else { return }
        entry.header = header
        let next = header?.stoodFor ?? []
        for node in entry.stoodFor where !next.contains(where: { $0 === node }) && live(node) { node.isHidden = false }
        for node in next where !node.isHidden { node.isHidden = true }
        entry.stoodFor = next
        reportRouteCovers()
        // The sheet's window is named as its title row says, for whoever asks AppKit (VoiceOver, the Window menu).
        let name = header?.title ?? ""
        let spokenTitle = header?.heading?.accessibleName ?? name
        if sheet.window.title != name { sheet.window.title = name }
        if sheet.window.accessibilityTitle() != spokenTitle { sheet.window.setAccessibilityTitle(spokenTitle) }
        let row = { (node: NodeView?, unshown: Bool) in
            node.map { (SheetHeader.words(of: $0, unshown: unshown && $0.cssVisibilityHidden), $0.id, !$0.disabled) }
        }
        chrome.onBack = { [weak presenter] in _ = presenter?.navigationHost.goBack() }
        let back = entry.route && entry.dialog.props["navigationBar"] != "none" && entry.routeBase !== entry.dialog && presenter.navigationHost.backOffered
        chrome.back.isEnabled = presenter.navigationHost.back != nil
        // The heading's authored typography on the title's words (LLP 1115 §2).
        let font = header?.heading?.authoredTitleFont(over: RouteChrome.titleFont) ?? RouteChrome.titleFont
        // A dialog's Escape is its own close request, which fires `cancel` (DialogsMac.swift), not its Cancel's press.
        let changed = chrome.show(title: header?.title, font: font, back: back, cancel: back ? nil : row(header?.cancel, entry.route), confirm: row(header?.confirm, false),
                                  escapes: entry.route && dismissalOwner(of: entry.dialog).props["closedby"] != "none")
        chrome.title.heading = header?.heading
        let cancelNode = back ? nil : header?.cancel
        let cancelSpoken = cancelNode.flatMap { $0.accessibleName.isEmpty ? nil : $0.accessibleName }
        (chrome.cancel as? RouteChromeButton)?.spokenLabel = cancelSpoken
        chrome.cancel.setAccessibilityLabel(cancelSpoken)
        chrome.cancel.setAccessibilityIdentifier(cancelNode?.props["testId"])
        (chrome.confirm as? RouteChromeButton)?.spokenLabel = header?.confirm?.accessibleName
        chrome.confirm.setAccessibilityLabel(header?.confirm?.accessibleName)
        chrome.confirm.setAccessibilityIdentifier(header?.confirm?.props["testId"])
        guard fits, changed else { return }
        // Its rows take another height: the content's maximum and the window's size follow.
        if let block = block(of: entry) { presenter.blocks.resize(entry.dialog, block) }
        sheet.refit()
    }

    /// The sheet has gone: what its rows stood for shows as authored again.
    func release(_ entry: Entry) {
        for node in entry.stoodFor where live(node) { node.isHidden = false }
        entry.stoodFor = []
        entry.header = nil
        reportRouteCovers()
    }

    /// The header's boxes the sheets' rows stand for are the platform's
    /// (D8.1), said in the step the rows show them and taken back when they stop.
    private func reportRouteCovers() {
        var covers: [UInt32: HostCover] = [:]
        for entry in entries where entry.sheet?.chrome != nil { for node in entry.stoodFor { covers[node.id] = .whole } }
        presenter?.covers.report("route-sheet", covers)
    }




}

extension RouteChrome {
    var backButton: NSButton { back }
    var cancelButton: NSButton { cancel }
    var confirmButton: NSButton { confirm }
}

extension DialogSheet {
    /// The route's sheet's own rows, while the sheet holds a modal route.
    var routeChrome: RouteChrome? { chrome as? RouteChrome }
}
#endif
