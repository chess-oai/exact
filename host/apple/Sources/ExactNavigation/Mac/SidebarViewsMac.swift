// @ref LLP 1115.002 D3, D1 — the sidebar's views: a split view controller
// whose first item is a real sidebar holding AppKit's source list, one row a
// root tab, and whose other item holds the session's view. What is AppKit's
// is used and left alone: the list has the system's row size style, so its
// rows follow the person's Sidebar icon size, and a row is a plain
// `NSTableCellView` whose image and title AppKit places, sizes and colours
// (the symbols in the accent, as it draws a sidebar's). Nothing here sets a
// row height, an inset, a font or a selection colour.
//
// On a narrow window the split view does what AppKit does (measured,
// LLP 1115.002 §1): the page narrows to its minimum, then the sidebar to
// its own, and then the window stops. The one number given is the page's
// minimum width, which the window had.
#if os(macOS)
import AppKit
import ExactKit

/// The window's content while the app's root tab bar is its sidebar, or a
/// stack of it shows a list beside its detail (LLP 1115.002 D4,
/// SplitMac.swift): the sidebar, the page, and the detail's pane. The
/// window's owner makes one when `ExactView.wantsWindowSidebar` or
/// `wantsWindowSplit` and installs it (`install(in:)`); `release()` gives
/// the view back. The page's pane is the list's column while a stack
/// splits, and the detail's pane is collapsed while none does.
public final class ExactSidebarController: NSSplitViewController {
    public let exactView: ExactView
    /// The source list; nil in a window whose app has no root tab bar for one.
    private let list: SidebarList?
    private let page: NSViewController
    /// The controller's split view, one of its own (`NSSplitViewController.h`, `splitView`: set before the
    /// view loads), so that it can leave the accessibility tree while a full-screen route covers it.
    private let splitSurface = SidebarSplitView()
    private(set) weak var footer: NodeView?
    private(set) weak var footerPane: BlockView?
    private var removeFooter: (() -> Void)?
    let middle: SplitMiddle
    let detail: SplitDetail
    let sidebarItem: NSSplitViewItem?
    let pageItem: NSSplitViewItem
    private(set) var middleItem: NSSplitViewItem?
    private(set) var inspectorItem: NSSplitViewItem?
    /// What Exact last wrote to each item from the element that projects it (`SplitItemsMac.swift`).
    let itemControls = SplitItemControls()
    private(set) weak var inspectorNode: NodeView?
    private(set) weak var inspectorPane: BlockView?
    private var inspectorPins: [NSLayoutConstraint] = []
    /// AppKit moves the divider of the visible sibling, even when a collapsed item follows it.
    private var inspectorDivider: Int? {
        splitViewItems.indices.dropLast().last { !splitViewItems[$0].isCollapsed }
    }
    private var configuringInspector = false
    /// Whether the current inspector item projects a `navigationInspector=true` modal route (LLP 1127 D14).
    private var inspectorRouteDriven = false
    private var inspectorWidthKey: String? { autosave.map { "Exact Inspector Width " + $0 } }
    private var inspectorHiddenKey: String? { autosave.map { "Exact Inspector Hidden " + $0 } }
    private lazy var inspectorWidth: Double? = inspectorWidthKey.flatMap { UserDefaults.standard.object(forKey: $0) as? Double }
    private lazy var inspectorHidden = inspectorHiddenKey.map { UserDefaults.standard.bool(forKey: $0) } ?? false

    let detailItem: NSSplitViewItem
    private let autosave: String?
    private let minimumPageWidth: CGFloat
    /// AppKit ignores `window.contentMinSize` under Auto Layout (`NSWindow.h`), so the split enforces it here.
    private lazy var splitMinimumWidth = splitView.widthAnchor.constraint(greaterThanOrEqualToConstant: 0)
    private var minWidthObservations: [NSKeyValueObservation] = []
    private var pins: [NSLayoutConstraint] = []
    private var pinnedCover: Bool?
    private var routeCoverPins: [NSLayoutConstraint] = []
    /// @ref LLP 1115.002 D7.6 — the view a full-screen route is shown in, over the split view (RouteCoverMac.swift).
    private(set) var routeCover: RouteCoverView?
    /// Whether a full-screen route covers the window's content, so that the split view under it is inert
    /// (`setCovered`).
    private(set) var contentCovered = false
    /// The sidebar is hidden because the author hid the tab bar on this
    /// screen: Exact's own hide, which the toolbar's button does not undo.
    private var hiddenForApp = false
    /// Whether this window has a sidebar's column: the owner makes another
    /// controller when the app gains or loses its root tab bar.
    public var hasSidebar: Bool { sidebarItem != nil }

    /// `autosaveName` names where the sidebar's width, and whether the
    /// person hid it, are kept (AppKit's own autosave), and the list
    /// column's width beside it; `minimumPageWidth` is the narrowest the
    /// page goes while no stack splits, which with the sidebar's minimum is
    /// the narrowest the window goes then. `sidebar`: whether the app's root
    /// tab bar is the window's sidebar. While a list shows beside its
    /// detail, the list's minimum is `listMinimum` and the detail's is
    /// `detailMinimum`; the window stops at the larger of those columns'
    /// minimums and its own `contentMinSize`.
    public init(view exact: ExactView, autosaveName: String?, minimumPageWidth: CGFloat, sidebar: Bool = true) {
        let list = sidebar ? SidebarList(host: exact.session.presenter.sidebarHost) : nil, page = NSViewController()
        page.view = NSView()
        exactView = exact
        self.list = list
        self.page = page
        middle = SplitMiddle(presenter: exact.session.presenter)
        detail = SplitDetail(presenter: exact.session.presenter)
        sidebarItem = list.map { NSSplitViewItem(sidebarWithViewController: $0) }
        pageItem = NSSplitViewItem(viewController: page)
        detailItem = NSSplitViewItem(viewController: detail)
        autosave = autosaveName
        self.minimumPageWidth = minimumPageWidth
        super.init(nibName: nil, bundle: nil)
        splitSurface.isVertical = true
        splitSurface.dividerStyle = .thin
        splitSurface.splitOwner = self
        splitView = splitSurface
        if minimumPageWidth > 0 { pageItem.minimumThickness = minimumPageWidth }
        if let sidebarItem { addSplitViewItem(sidebarItem) }
        addSplitViewItem(pageItem)
        addSplitViewItem(detailItem)
        splitView.autosaveName = autosaveName
        // Whatever the autosave kept of the detail's pane, a stack that splits is what shows it.
        detailItem.isCollapsed = true
        exact.translatesAutoresizingMaskIntoConstraints = false
        page.view.addSubview(exact)
        pin()
        exact.windowSpan = view
        exact.session.presenter.sidebarHost.attach(self)
        exact.session.presenter.navigationHost.split.attach(self)
    }
    public required init?(coder: NSCoder) { nil }

    /// The view fills its pane: under the title bar and toolbar, which are
    /// over the pane's top in a full-size content window, or the whole pane
    /// under `viewport-fit=cover`, where the page reads the bar as its top
    /// inset itself.
    private func pin() {
        // Removing the page can synchronously reset its toolbar and call
        // viewportFitChanged while release is still on the stack.
        guard exactView.superview === page.view else { return }
        let cover = exactView.underlapsChrome
        guard cover != pinnedCover else { return }
        pinnedCover = cover
        NSLayoutConstraint.deactivate(pins)
        pins = contentPins(exactView, in: page.view, cover: cover)
        NSLayoutConstraint.activate(pins)
        middle.pin(cover: cover)
        detail.pin(cover: cover)
        pinInspector()
        pinRouteCover()
    }
    /// The first root's `viewport-fit` changed (the owner's hook).
    public func viewportFitChanged() { pin() }

    /// Make this the window's content, at the size its content has. The
    /// window is made full-size-content first, and that order is AppKit's:
    /// it decides a source list's top padding when the list enters its
    /// window. One that enters a window whose content stops under the title
    /// bar is given 10 points above its first row and keeps them when the
    /// bar comes over it afterwards; one that enters a full-size-content
    /// window starts under the bar, as a hand-built app's does (measured,
    /// LLP 1115.002 §1).
    public func install(in window: NSWindow) {
        listPlacement = nil
        if !window.styleMask.contains(.fullSizeContentView) { window.styleMask.insert(.fullSizeContentView) }
        // The window takes its content's size: the one it has.
        view.frame = NSRect(origin: .zero, size: window.contentView?.frame.size ?? window.frame.size)
        window.contentViewController = self
        // In its window now: a stack that splits shows its pane, with no batch to say so.
        exactView.session.presenter.navigationHost.split.sync()
    }

    /// The view leaves the pane, placed by frames again: the owner makes it
    /// the window's content when the root has no tab bar for a sidebar and
    /// no stack that splits.
    public func release() {
        // The view's next fit, in whatever holds it then, reports its own width
        if exactView.windowSpan === view { exactView.windowSpan = nil }
        observeWindowMinimum(nil)
        releaseItemControls()
        exactView.session.presenter.navigationHost.split.detach(self)
        exactView.session.presenter.sidebarHost.detach(self)
        NSLayoutConstraint.deactivate(pins)
        pins = []
        pinnedCover = nil
        guard exactView.superview === page.view else { return }
        exactView.removeFromSuperview()
        exactView.translatesAutoresizingMaskIntoConstraints = true
    }

    /// Whether this is the content of a window that shows `presenter`'s view.
    func holds(_ presenter: Presenter) -> Bool {
        exactView.session.presenter === presenter && exactView.superview === page.view && view.window != nil
    }
    var collapsed: Bool { sidebarItem?.isCollapsed ?? true }
    var sidebarWidth: CGFloat { list?.view.frame.width ?? 0 }
    /// Whether a person could reach a row: the sidebar is in a window and showing.
    var rowsReachable: Bool { view.window != nil && sidebarItem?.isCollapsed == false }
    /// The source list (the tests').
    var table: NSTableView { list?.table ?? NSTableView() }

    /// The cover's view, made when a full-screen route first needs it: over the split view, in the box the page
    /// has alone in a window.
    func installRouteCover() -> RouteCoverView {
        if let routeCover { return routeCover }
        let cover = RouteCoverView(presenter: exactView.session.presenter)
        cover.blocksInput = contentCovered
        cover.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(cover, positioned: .above, relativeTo: splitView)
        routeCover = cover
        pinRouteCover()
        view.layoutSubtreeIfNeeded()
        return cover
    }

    private func pinRouteCover() {
        guard let routeCover else { return }
        NSLayoutConstraint.deactivate(routeCoverPins)
        routeCoverPins = contentPins(routeCover, in: view, cover: exactView.underlapsChrome)
        NSLayoutConstraint.activate(routeCoverPins)
    }

    /// AppKit's own parts of the split view are inert under a cover that shows a route: its dividers answer no
    /// rectangle, its sidebar and inspector do not toggle, it serves no accessibility children (the sidebar's
    /// list, the splitters, the empty detail's words), and a first responder in it gives the keyboard up. The
    /// session's nodes are inert by `Presenter.coverBlocks`.
    func setCovered(_ covered: Bool) {
        guard covered != contentCovered else { return }
        contentCovered = covered
        routeCover?.blocksInput = covered
        splitSurface.covered = covered
        list?.table.covered = covered
        guard let window = view.window else { return }
        window.invalidateCursorRects(for: splitView)
        if covered, let focus = exactView.session.presenter.dialogs.focusOwner(window), focus.isDescendant(of: splitView) {
            window.makeFirstResponder(nil)
        }
    }

    /// A covered divider neither drags nor shows its cursor.
    public override func splitView(_ splitView: NSSplitView, effectiveRect proposed: NSRect,
                                   forDrawnRect drawn: NSRect, ofDividerAt index: Int) -> NSRect {
        let rect = contentCovered ? .zero : super.splitView(splitView, effectiveRect: proposed, forDrawnRect: drawn, ofDividerAt: index)
        dividerRects[index] = rect
        return rect
    }

    func show(_ shown: SidebarHost.Shown) {
        guard let list, let sidebarItem else { return }
        list.show(shown)
        if shown.hidden, !hiddenForApp {
            // The person's own hide stands, and there is nothing of Exact's
            // to undo later. Else Exact hides it, unsaved: what is kept for
            // the next launch stays the person's.
            guard !sidebarItem.isCollapsed else { return }
            splitView.autosaveName = nil
            sidebarItem.isCollapsed = true
            hiddenForApp = true
            placeList()
        } else if !shown.hidden, hiddenForApp {
            sidebarItem.isCollapsed = false
            splitView.autosaveName = autosave
            hiddenForApp = false
            placeList()
        }
    }

    func syncSidebarDragTypes(_ types: [NSPasteboard.PasteboardType]) {
        list?.syncDragTypes(types)
    }

    /// The accessory owns the footer's view. Its width lays out the authored subtree, whose
    /// measured height in turn leaves that much space below the last sidebar row.
    func showFooter(_ node: NodeView?) {
        guard footer !== node || (node == nil && removeFooter != nil) else { return }
        let presenter = exactView.session.presenter
        defer { presenter.keyViewLoopStale = true }
        if let footer { presenter.blocks.release(footer) }
        footerPane = nil
        removeFooter?()
        removeFooter = nil
        footer = node
        guard let node, let sidebarItem, let list else { return }
        let pane = BlockView(frame: NSRect(x: 0, y: 0, width: sidebarWidth, height: node.frame.height))
        let height = pane.heightAnchor.constraint(equalToConstant: node.frame.height)
        height.isActive = true
        if #available(macOS 26, *) {
            let accessory = NSSplitViewItemAccessoryViewController()
            accessory.view = pane
            sidebarItem.addBottomAlignedAccessoryViewController(accessory)
            removeFooter = { accessory.removeFromParent() }
        } else {
            list.setFooter(pane)
            removeFooter = { [weak list] in list?.setFooter(nil) }
        }
        footerPane = pane
        pane.sizeChanged = { [weak self] _ in self?.resizeFooter() }
        pane.pointerTracking = { [weak presenter] event in presenter?.trackPointer(event) }
        presenter.blocks.show(node, in: pane, block: footerBlock(in: pane), owner: false) { size in
            if height.constant != size.height { height.constant = size.height }
        }
    }

    private func footerBlock(in pane: BlockView) -> HostBlock {
        HostBlock(width: .size(pane.bounds.width), height: .atMost(max(1, view.bounds.height)))
    }

    private func resizeFooter() {
        guard let footer, let pane = footerPane else { return }
        exactView.session.presenter.blocks.resize(footer, footerBlock(in: pane))
    }

    public override func viewDidLayout() {
        super.viewDidLayout()
        placeList()
        resizeFooter()
        exactView.fit() // the window's width may have changed beside a page that kept its own
    }

    func showInspector(_ shape: RouteInspector?, node: NodeView?, routeDriven: Bool = false) {
        guard !configuringInspector else { return }
        configuringInspector = true
        let before = (inspectorItem?.isCollapsed, inspectorItem?.minimumThickness, inspectorItem?.maximumThickness, inspectorNode?.id)
        defer {
            configuringInspector = false
            if before != (inspectorItem?.isCollapsed, inspectorItem?.minimumThickness, inspectorItem?.maximumThickness, inspectorNode?.id) { placeList() }
        }
        let presenter = exactView.session.presenter
        if let old = inspectorNode, old !== node {
            inspectorNode = nil
            presenter.blocks.release(old)
            presenter.keyViewLoopStale = true
        }
        guard let shape, let node else {
            inspectorRouteDriven = false
            if let item = inspectorItem {
                NSLayoutConstraint.deactivate(inspectorPins)
                inspectorPins = []
                inspectorPane = nil
                inspectorItem = nil
                removeSplitViewItem(item)
            }
            return
        }
        let installing = inspectorItem == nil
        let item: NSSplitViewItem
        if let inspectorItem { item = inspectorItem }
        else {
            let content = NSViewController(), pane = BlockView(frame: .zero)
            content.view = NSView()
            pane.translatesAutoresizingMaskIntoConstraints = false
            content.view.addSubview(pane)
            inspectorPane = pane
            item = NSSplitViewItem(inspectorWithViewController: content)
            inspectorItem = item
            pinInspector()
            pane.sizeChanged = { [weak self] _ in self?.resizeInspector() }
            pane.positionChanged = { [weak self] in self?.resizeInspector() }
            pane.pointerTracking = { [weak presenter] event in presenter?.trackPointer(event) }
        }
        let min = shape.minimum ?? NSSplitViewItem.unspecifiedDimension
        let max = shape.maximum.map { Swift.max($0, shape.minimum ?? 0) } ?? NSSplitViewItem.unspecifiedDimension
        if item.minimumThickness != min { item.minimumThickness = min }
        if item.maximumThickness != max { item.maximumThickness = max }
        let changed = inspectorNode !== node
        let wasRouteDriven = inspectorRouteDriven
        inspectorRouteDriven = routeDriven
        if installing { addSplitViewItem(item) }
        guard let pane = inspectorPane else { return }
        let hidden = routeDriven ? false : installing || wasRouteDriven ? inspectorHidden : item.isCollapsed
        if !hidden, item.isCollapsed { item.isCollapsed = false }
        if changed {
            inspectorNode = node
            if !item.isCollapsed, view.window != nil, let divider = inspectorDivider {
                splitView.layoutSubtreeIfNeeded()
                let width = inspectorWidth ?? shape.width
                splitView.setPosition(splitView.bounds.maxX - width - splitView.dividerThickness,
                                      ofDividerAt: divider)
                splitView.layoutSubtreeIfNeeded()
            }
        }
        // Hidden only once the divider is placed: an item collapsed before that reopened at its minimum thickness,
        // not the person's width (macOS 27.2.1).
        if hidden, !item.isCollapsed { item.isCollapsed = true }
        guard changed else { return }
        let size = CGSize(width: pane.bounds.width > 0 ? pane.bounds.width : shape.width,
                          height: pane.bounds.height > 0 ? pane.bounds.height : view.bounds.height)
        presenter.blocks.show(node, in: pane, block: HostBlock(width: .fill(size.width), height: .fill(size.height)),
                              placement: presenter.navigationHost.split.placement(of: node, in: pane))
        presenter.keyViewLoopStale = true
    }

    private func pinInspector() {
        guard let pane = inspectorPane, let container = pane.superview else { return }
        NSLayoutConstraint.deactivate(inspectorPins)
        let cover = exactView.underlapsChrome, safe = container.safeAreaLayoutGuide
        inspectorPins = [pane.leadingAnchor.constraint(equalTo: container.leadingAnchor),
                         pane.trailingAnchor.constraint(equalTo: container.trailingAnchor),
                         pane.topAnchor.constraint(equalTo: cover ? container.topAnchor : safe.topAnchor),
                         pane.bottomAnchor.constraint(equalTo: cover ? container.bottomAnchor : safe.bottomAnchor)]
        NSLayoutConstraint.activate(inspectorPins)
    }

    private func resizeInspector() {
        guard let node = inspectorNode, let pane = inspectorPane, inspectorItem?.isCollapsed == false,
              pane.bounds.width > 0, pane.bounds.height > 0 else { return }
        let presenter = exactView.session.presenter
        presenter.blocks.resize(node, HostBlock(width: .fill(pane.bounds.width), height: .fill(pane.bounds.height)),
                                placement: presenter.navigationHost.split.placement(of: node, in: pane))
    }

    private func recordInspectorHidden(_ hidden: Bool) {
        inspectorHidden = hidden
        if let key = inspectorHiddenKey { UserDefaults.standard.set(hidden, forKey: key) }
    }

    public override func toggleInspector(_ sender: Any?) {
        guard !contentCovered, let item = inspectorItem else { return }
        if inspectorRouteDriven, let route = inspectorNode {
            _ = exactView.session.presenter.navigationHost.dismiss(route)
            return
        }
        recordInspectorHidden(!item.isCollapsed)
        if inspectorHidden, let width = inspectorItem?.viewController.view.frame.width, width > 0 {
            inspectorWidth = width
            if let key = inspectorWidthKey { UserDefaults.standard.set(width, forKey: key) }
        }
        super.toggleInspector(sender)
    }

    public override func validateUserInterfaceItem(_ item: NSValidatedUserInterfaceItem) -> Bool {
        if item.action == #selector(toggleInspector(_:)), contentCovered || inspectorItem == nil { return false }
        if item.action == #selector(toggleSidebar(_:)), contentCovered || hiddenForApp || sidebarItem == nil { return false }
        return super.validateUserInterfaceItem(item)
    }
    public override func toggleSidebar(_ sender: Any?) {
        if !contentCovered, !hiddenForApp, sidebarItem != nil { super.toggleSidebar(sender) }
    }

    // MARK: A list and its detail (LLP 1115.002 D4)

    /// AppKit's sidebar minimum width (measured, LLP 1115.002 §1), also used as
    /// the leading column's minimum when a three-column stack splits without a tab sidebar.
    static let sidebarMinimum: CGFloat = 144
    /// Default primary column width for a three-column split when no width is authored.
    static let triplePrimaryWidth: CGFloat = 220
    /// AppKit's minimum for a content list's column (measured, LLP 1115.002
    /// §1: `NSSplitViewItem(contentListWithViewController:)`, 200 points at
    /// holding priority 255), given to the page's pane while it is a list's
    /// column. The item itself stays the page's: a split view item's kind
    /// is said when it is made, and a content list has a maximum, which the
    /// page alone in its window must not have.
    static let listMinimum: CGFloat = 200
    /// The list column's width where neither the author (`navigationSplit`)
    /// nor the person (a drag of the divider) has said one: the shared
    /// rule's own (LLP 1116.004 D1.2), as an AppKit list opens at the width
    /// its view names.
    static let listWidth: CGFloat = 320
    /// The detail pane's minimum width beside a list (LLP 1115.002 D4), independent of `host.macos.window.minWidth`.
    static let detailMinimum: CGFloat = 320
    /// Whether the detail's pane shows beside the list's column.
    private(set) var splits = false
    /// Whether the current split is a three-column stack (`Runner::stack_split_triple`, LLP 1127 D1).
    private(set) var tripleSplit = false
    private var authoredWidth: CGFloat?
    private var authoredMiddleWidth: CGFloat?
    private struct ListPlacement {
        var placed: CGFloat
        var asked: CGFloat
        var middlePlaced: CGFloat?
        var middleAsked: CGFloat?
        var span: CGFloat
        var splitWidth: CGFloat
    }
    /// Last laid-out split columns state: widths AppKit actually gave, wanted widths asked for, columns span, and split width.
    private var listPlacement: ListPlacement?
    /// Active divider press: tracked divider index (`primaryDivider` or `listDivider`), mouse-down identity, split width, resize-blocked event, and dragged width.
    private var dividerTrack: (divider: Int?, windowNumber: Int, downTime: TimeInterval, splitWidth: CGFloat, blockedEvent: NSEvent?, draggedWidth: CGFloat?)?
    private var dividerRects: [Int: NSRect] = [:]
    private var placing = false
    /// The divider right after the primary/page column.
    var primaryDivider: Int { sidebarItem == nil ? 0 : 1 }
    /// The divider between the list column (page in 2-column, middle in 3-column) and the detail pane.
    var listDivider: Int { primaryDivider + (middleItem == nil ? 0 : 1) }
    /// Where the middle column's route is shown in a three-column split.
    var middlePane: BlockView { middle.loadViewIfNeeded(); return middle.pane }
    /// Where the detail's routes are shown.
    var detailPane: BlockView { detail.loadViewIfNeeded(); return detail.pane }
    var listColumnWidth: CGFloat { page.view.frame.width }
    var middleWidth: CGFloat { middleItem != nil ? middle.view.frame.width : 0 }
    var detailWidth: CGFloat { splits ? detail.view.frame.width : 0 }
    private var primaryMinimum: CGFloat { tripleSplit ? Self.sidebarMinimum : Self.listMinimum }
    private var widthKey: String? { autosave.map { "Exact Split List Width " + $0 } }
    private var middleWidthKey: String? { autosave.map { "Exact Split Middle Width " + $0 } }
    private var wantedListWidth: CGFloat {
        let chosen = view.window.flatMap { exactView.session.presenter.navigationHost.split.windowListWidth(in: $0) } ?? persistedWidth
        let fallback = tripleSplit ? Self.triplePrimaryWidth : Self.listWidth
        return max(primaryMinimum, chosen ?? authoredWidth ?? fallback)
    }
    private var wantedMiddleWidth: CGFloat {
        let chosen = view.window.flatMap { exactView.session.presenter.navigationHost.split.windowMiddleWidth(in: $0) } ?? persistedMiddleWidth
        return max(Self.listMinimum, chosen ?? authoredMiddleWidth ?? Self.listWidth)
    }

    /// Whether the window is wide enough to hold a trailing inspector column beside the active panes without squeezing below minimums.
    func canFitInspector(minWidth: CGFloat, splits: Bool, triple: Bool, hasMiddle: Bool) -> Bool {
        guard let window = view.window else { return true }
        let available = window.contentLayoutRect.width
        guard available > 0 else { return true }
        let divider = splitView.dividerThickness
        let sidebar = sidebarItem?.isCollapsed == false ? Self.sidebarMinimum : 0
        let columns: CGFloat
        if splits {
            let primary = triple ? Self.sidebarMinimum : Self.listMinimum
            let middle = hasMiddle ? Self.listMinimum + divider : 0
            columns = sidebar + primary + divider + middle + Self.detailMinimum
        } else {
            columns = sidebar + max(Self.detailMinimum, minimumPageWidth)
        }
        return available + 0.5 >= columns + divider + minWidth
    }

    /// Show the detail's pane beside the page, which is then the list's
    /// column, `width` wide (nil: the person's, else the rule's); or with
    /// `on` false take the pane away, and the page has the window. When
    /// `hasMiddle` is true, insert an AppKit content-list column between the
    /// primary and detail panes (LLP 1127 D1). `empty`: the detail pane shows
    /// no route, and says so.
    func split(_ on: Bool, triple: Bool = false, width: CGFloat?, middle hasMiddle: Bool = false, middleWidth: CGFloat? = nil, empty: Bool) {
        loadViewIfNeeded()
        detail.show(empty: on && empty)
        let wantMiddle = on && hasMiddle
        authoredWidth = on ? width : nil
        authoredMiddleWidth = wantMiddle ? middleWidth : nil
        let structureChanged = on != splits || detailItem.isCollapsed == on
            || (on && triple) != tripleSplit || (middleItem != nil) != wantMiddle
        // AppKit may restore the native divider after the initial collapse.
        if structureChanged {
            splits = on
            tripleSplit = on && triple
            placing = true
            defer { placing = false }
            let none = NSSplitViewItem.unspecifiedDimension
            if wantMiddle, middleItem == nil {
                let item = NSSplitViewItem(contentListWithViewController: middle)
                item.minimumThickness = Self.listMinimum
                item.maximumThickness = none
                item.holdingPriority = .init(255)
                item.canCollapse = false
                middleItem = item
                middle.pin(cover: exactView.underlapsChrome)
                let saved = splitView.autosaveName
                if sidebarItem == nil { splitView.autosaveName = nil }
                insertSplitViewItem(item, at: primaryDivider + 1)
                if sidebarItem == nil { splitView.autosaveName = saved }
            } else if !wantMiddle, let item = middleItem {
                middleItem = nil
                let saved = splitView.autosaveName
                if sidebarItem == nil { splitView.autosaveName = nil }
                removeSplitViewItem(item)
                if sidebarItem == nil { splitView.autosaveName = saved }
            }
            pageItem.minimumThickness = on ? primaryMinimum : minimumPageWidth > 0 ? minimumPageWidth : none
            pageItem.holdingPriority = on ? .init(wantMiddle ? 260 : 255) : .defaultLow
            detailItem.minimumThickness = on ? Self.detailMinimum : none
            detailItem.isCollapsed = !on
            listPlacement = nil
            // Now, not at the next display: the page is laid out at its column's width before it is seen.
            if view.window != nil { splitView.layoutSubtreeIfNeeded() }
        }
        guard on, view.window != nil else { return }
        let middleMismatch = wantMiddle && listPlacement?.middleAsked != wantedMiddleWidth
        if listPlacement?.asked != wantedListWidth || middleMismatch { placeList() }
    }

    fileprivate func observeWindowMinimum(_ window: NSWindow?) {
        let sync: (NSWindow, Any) -> Void = { [weak self] w, _ in
            let minimum = w.contentMinSize.width
            self?.splitMinimumWidth.constant = minimum
            self?.splitMinimumWidth.isActive = minimum > 0
        }
        minWidthObservations = window.map {
            [$0.observe(\.contentMinSize, options: [.new], changeHandler: sync),
             $0.observe(\.minSize, options: [.new], changeHandler: sync)]
        } ?? []
        if let window { sync(window, ()) } else { splitMinimumWidth.isActive = false }
    }

    /// Arranged subviews for primary, optional middle, and detail; child frames lag during `NSSplitView` resize notifications.
    private var splitColumns: (primary: NSView, middle: NSView?, detail: NSView)? {
        let arranged = splitView.arrangedSubviews
        guard arranged.indices.contains(listDivider + 1) else { return nil }
        return (arranged[primaryDivider], middleItem == nil ? nil : arranged[listDivider], arranged[listDivider + 1])
    }

    /// Places the split columns when wanted widths change, or when squeezed columns have room again.
    private func placeList() {
        guard splits, !placing, dividerTrack == nil, !configuringInspector,
              view.window != nil, splitView.bounds.width > 0 else { return }
        placing = true
        defer {
            placing = false
            exactView.session.presenter.toolbar.fitListSeparator()
        }
        splitView.layoutSubtreeIfNeeded()
        guard let columns = splitColumns else { return }
        let wantPrimary = wantedListWidth
        let rtl = splitView.userInterfaceLayoutDirection == .rightToLeft
        if let middleView = columns.middle {
            let curPrimary = columns.primary.frame.width, curMiddle = middleView.frame.width
            let span = curPrimary + curMiddle + columns.detail.frame.width
            guard span > 0 else { return }
            let wantMiddle = wantedMiddleWidth
            let targetPrimary = min(wantPrimary, max(primaryMinimum, span - Self.listMinimum - Self.detailMinimum))
            let targetMiddle = min(wantMiddle, max(Self.listMinimum, span - targetPrimary - Self.detailMinimum))
            if let prior = listPlacement, prior.asked == wantPrimary, prior.middleAsked == wantMiddle,
               let priorMiddle = prior.middlePlaced,
               !(curPrimary < targetPrimary - 0.25 && (span > prior.span + 0.25 || curPrimary < prior.placed - 0.25)),
               !(curMiddle < targetMiddle - 0.25 && (span > prior.span + 0.25 || curMiddle < priorMiddle - 0.25)) {
                let keptPrimary = min(max(prior.placed, curPrimary), max(targetPrimary, curPrimary))
                let keptMiddle = min(max(priorMiddle, curMiddle), max(targetMiddle, curMiddle))
                let squeezed = curPrimary < wantPrimary - 0.25 || curMiddle < wantMiddle - 0.25
                listPlacement = ListPlacement(placed: keptPrimary, asked: wantPrimary, middlePlaced: keptMiddle, middleAsked: wantMiddle,
                                              span: squeezed ? min(prior.span, span) : span, splitWidth: splitView.bounds.width)
                return
            }
            if abs(curPrimary - targetPrimary) > 0.25 || abs(curMiddle - targetMiddle) > 0.25 {
                let primaryFrame = columns.primary.frame
                let start = rtl ? splitView.bounds.maxX - primaryFrame.maxX : primaryFrame.minX
                splitView.setPosition(start + targetPrimary, ofDividerAt: primaryDivider)
                splitView.layoutSubtreeIfNeeded()
                splitView.setPosition(start + targetPrimary + splitView.dividerThickness + targetMiddle, ofDividerAt: listDivider)
                splitView.layoutSubtreeIfNeeded()
            }
            let placedPrimary = columns.primary.frame.width, placedMiddle = middleView.frame.width
            listPlacement = ListPlacement(placed: placedPrimary, asked: wantPrimary, middlePlaced: placedMiddle, middleAsked: wantMiddle,
                                          span: placedPrimary + placedMiddle + columns.detail.frame.width, splitWidth: splitView.bounds.width)
            return
        }
        let current = columns.primary.frame.width, span = current + columns.detail.frame.width
        guard span > 0 else { return }
        let target = min(wantPrimary, max(primaryMinimum, span - Self.detailMinimum))
        if let prior = listPlacement, prior.asked == wantPrimary, prior.middleAsked == nil,
           !(current < target - 0.25 && (span > prior.span + 0.25 || current < prior.placed - 0.25)) {
            // Keep the last placement's span while squeezed and placed width while below target so small steps accumulate.
            let keptPlaced = min(max(prior.placed, current), max(target, current))
            let keptSpan = current < wantPrimary - 0.25 ? min(prior.span, span) : span
            listPlacement = ListPlacement(placed: keptPlaced, asked: wantPrimary, middlePlaced: nil, middleAsked: nil,
                                          span: keptSpan, splitWidth: splitView.bounds.width)
            return
        }
        if abs(current - target) > 0.25 {
            // In RTL, AppKit measures `setPosition` from the split view's leading (right) edge.
            let list = columns.primary.frame
            let start = rtl ? splitView.bounds.maxX - list.maxX : list.minX
            splitView.setPosition(start + target, ofDividerAt: primaryDivider)
            splitView.layoutSubtreeIfNeeded()
        }
        let placed = columns.primary.frame.width
        listPlacement = ListPlacement(placed: placed, asked: wantPrimary, middlePlaced: nil, middleAsked: nil,
                                      span: placed + columns.detail.frame.width, splitWidth: splitView.bounds.width)
    }

    fileprivate func trackSplitMouseDown(_ event: NSEvent, perform: () -> Void) {
        dividerRects.removeAll(keepingCapacity: true)
        guard splits, !contentCovered, let parent = splitView.superview,
              splitView.hitTest(parent.convert(event.locationInWindow, from: nil)) === splitView else {
            perform()
            return
        }
        let point = splitView.convert(event.locationInWindow, from: nil)
        let hitMiddle = middleItem != nil && dividerRects[listDivider]?.contains(point) == true
        let hitPrimary = !hitMiddle && dividerRects[primaryDivider]?.contains(point) == true
        if event.clickCount == 2, hitMiddle || hitPrimary {
            if hitMiddle { setChosenMiddle(nil, persist: true) } else { setChosen(nil, persist: true) }
            placeList()
            return
        }
        let tracked: Int? = hitMiddle ? listDivider : (hitPrimary ? primaryDivider : nil)
        let before = hitMiddle ? (splitColumns?.middle?.frame.width ?? middle.view.frame.width)
            : (splitColumns?.primary.frame.width ?? page.view.frame.width)
        dividerTrack = (tracked, event.windowNumber, event.timestamp, splitView.bounds.width, nil, nil)
        perform()
        let dragged = dividerTrack?.draggedWidth
        dividerTrack = nil
        guard splits else { return }
        guard let tracked, let after = dragged, abs(after - before) > 0.01 else {
            placeList()
            return
        }
        if tracked == listDivider && middleItem != nil {
            assert(after >= Self.listMinimum)
            setChosenMiddle(after, persist: true)
        } else {
            assert(after >= primaryMinimum)
            setChosen(after, persist: true)
        }
        listPlacement = nil
        placeList()
    }

    /// Widths persisted from pointer drags of the primary and middle dividers, read once from defaults.
    private lazy var persistedWidth: CGFloat? = widthKey.flatMap { UserDefaults.standard.object(forKey: $0) as? Double }.map { CGFloat($0) }
    private lazy var persistedMiddleWidth: CGFloat? = middleWidthKey.flatMap { UserDefaults.standard.object(forKey: $0) as? Double }.map { CGFloat($0) }

    private func setChosen(_ width: CGFloat?, persist: Bool) {
        if persist, let widthKey {
            persistedWidth = width
            if let width { UserDefaults.standard.set(Double(width), forKey: widthKey) }
            else { UserDefaults.standard.removeObject(forKey: widthKey) }
        }
        guard let window = view.window else { return }
        exactView.session.presenter.navigationHost.split.setWindowListWidth(persist && widthKey != nil ? nil : width, in: window)
    }

    private func setChosenMiddle(_ width: CGFloat?, persist: Bool) {
        if persist, let middleWidthKey {
            persistedMiddleWidth = width
            if let width { UserDefaults.standard.set(Double(width), forKey: middleWidthKey) }
            else { UserDefaults.standard.removeObject(forKey: middleWidthKey) }
        }
        guard let window = view.window else { return }
        exactView.session.presenter.navigationHost.split.setWindowMiddleWidth(persist && middleWidthKey != nil ? nil : width, in: window)
    }

    /// The inspector's divider moved: keep its width across collapses and launches. The list column is never
    /// persisted from here because `NSSplitViewDidResizeSubviewsNotification` names the divider for resize and
    /// layout events too (`NSSplitView.h`); a list-divider move at an unchanged split width and span is kept for
    /// this window only so assistive-technology moves survive later widening without writing defaults.
    public override func splitViewDidResizeSubviews(_ notification: Notification) {
        super.splitViewDidResizeSubviews(notification)
        if !configuringInspector, let item = inspectorItem {
            if !inspectorRouteDriven, item.isCollapsed != inspectorHidden {
                recordInspectorHidden(item.isCollapsed)
            }
            if !item.isCollapsed,
               let divider = inspectorDivider, notification.userInfo?["NSSplitViewDividerIndex"] as? Int == divider {
                let width = item.viewController.view.frame.width
                if width > 0 {
                    inspectorWidth = width
                    if let key = inspectorWidthKey { UserDefaults.standard.set(width, forKey: key) }
                }
            }
        }
        guard splits, !placing, !configuringInspector, let columns = splitColumns else { return }
        defer { exactView.session.presenter.toolbar.fitListSeparator() }
        let movedDivider = notification.userInfo?["NSSplitViewDividerIndex"] as? Int
        if var track = dividerTrack {
            let widthChanged = abs(splitView.bounds.width - track.splitWidth) > 0.01
            track.splitWidth = splitView.bounds.width
            if widthChanged { track.blockedEvent = NSApp.currentEvent }
            if let tracked = track.divider, !widthChanged, let event = NSApp.currentEvent, event.type == .leftMouseDragged,
               event !== track.blockedEvent, event.windowNumber == track.windowNumber, event.timestamp >= track.downTime,
               movedDivider == tracked {
                if tracked == listDivider, let middleView = columns.middle, middleView.frame.width >= Self.listMinimum {
                    track.draggedWidth = middleView.frame.width
                } else if tracked == primaryDivider, columns.primary.frame.width >= primaryMinimum {
                    track.draggedWidth = columns.primary.frame.width
                }
            }
            dividerTrack = track
            return
        }
        guard let prior = listPlacement, abs(splitView.bounds.width - prior.splitWidth) <= 0.01 else { return }
        let curPrimary = columns.primary.frame.width
        let curMiddle = columns.middle?.frame.width
        let span = curPrimary + (curMiddle ?? 0) + columns.detail.frame.width
        if abs(span - prior.span) > 0.25 {
            placeList()
        } else if let middleView = columns.middle, movedDivider == listDivider,
                  let priorMiddle = prior.middlePlaced, abs(middleView.frame.width - priorMiddle) > 0.25,
                  middleView.frame.width >= Self.listMinimum {
            setChosenMiddle(middleView.frame.width, persist: false)
            listPlacement = ListPlacement(placed: curPrimary, asked: prior.asked, middlePlaced: middleView.frame.width,
                                          middleAsked: middleView.frame.width, span: span, splitWidth: prior.splitWidth)
        } else if movedDivider == primaryDivider, abs(curPrimary - prior.placed) > 0.25, curPrimary >= primaryMinimum {
            setChosen(curPrimary, persist: false)
            listPlacement = ListPlacement(placed: curPrimary, asked: curPrimary, middlePlaced: curMiddle,
                                          middleAsked: prior.middleAsked, span: span, splitWidth: prior.splitWidth)
        }
    }
}

/// The middle column's pane in a three-column split (LLP 1127 D1): holds the
/// supplementary list route in a containing block of its size, on the page's ground.
final class SplitMiddle: NSViewController {
    let pane = BlockView(frame: .zero)
    private let ground: SplitGround
    private var pins: [NSLayoutConstraint] = []

    init(presenter: Presenter) {
        ground = SplitGround(presenter: presenter)
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { nil }

    override func loadView() {
        let view = NSView()
        ground.frame = view.bounds
        ground.autoresizingMask = [.width, .height]
        ground.sync()
        view.addSubview(ground)
        pane.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(pane)
        self.view = view
        pin(cover: false)
    }

    func pin(cover: Bool) {
        guard isViewLoaded else { return }
        NSLayoutConstraint.deactivate(pins)
        pins = contentPins(pane, in: view, cover: cover)
        NSLayoutConstraint.activate(pins)
    }

    func groundChanged() { if isViewLoaded { ground.sync() } }
}

/// The detail's pane: a view that holds the routes shown beside the list,
/// each laid out in a containing block of its size (BlockHostMac.swift), on
/// the page's ground; and what a split view shows with nothing selected.
final class SplitDetail: NSViewController {
    let pane = BlockView(frame: .zero)
    private let ground: SplitGround
    private let nothing = NSTextField(labelWithString: "")
    private var pins: [NSLayoutConstraint] = []

    init(presenter: Presenter) {
        ground = SplitGround(presenter: presenter)
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { nil }

    override func loadView() {
        let view = NSView()
        ground.frame = view.bounds
        ground.autoresizingMask = [.width, .height]
        ground.sync()
        view.addSubview(ground)
        pane.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(pane)
        // AppKit's own words for nothing selected (its bindings' marker,
        // `noSelection`), in the look of the system's view for
        // nothing to show, SwiftUI's `ContentUnavailableView` with a label
        // of words alone (measured on macOS 27.0: the title-3 text style,
        // 15 points, regular, in the middle; `#929292` on a white window
        // and `#a9a9a9` on a dark one's `#252525`, which is neither the
        // secondary nor the tertiary label colour of AppKit).
        nothing.stringValue = Self.noSelection
        nothing.font = .preferredFont(forTextStyle: .title3)
        nothing.textColor = NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? NSColor(white: 1, alpha: 0.605) : NSColor(white: 0, alpha: 0.427)
        }
        nothing.alignment = .center
        nothing.lineBreakMode = .byTruncatingTail
        nothing.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        nothing.translatesAutoresizingMaskIntoConstraints = false
        nothing.isHidden = true
        nothing.setAccessibilityIdentifier("exact.split.empty")
        view.addSubview(nothing)
        // The words fit their pane where it has the room; they give it no minimum (AppKit gives a detail none).
        let fits = nothing.widthAnchor.constraint(lessThanOrEqualTo: pane.widthAnchor, constant: -32)
        fits.priority = .init(240)
        NSLayoutConstraint.activate([nothing.centerXAnchor.constraint(equalTo: pane.centerXAnchor), nothing.centerYAnchor.constraint(equalTo: pane.centerYAnchor), fits])
        self.view = view
        pin(cover: false)
    }

    /// "No Selection" in the app's language, as AppKit's bindings say it for
    /// an empty selection. AppKit's strings follow the app's localization,
    /// not the person's first language: an app in English alone says it in
    /// English.
    static let noSelection = noSelection(in: Bundle.main.preferredLocalizations)
    static func noSelection(in localizations: [String]) -> String {
        Bundle.preferredLocalizations(from: Array(noSelectionWords.keys), forPreferences: localizations).first.flatMap { noSelectionWords[$0] } ?? "No Selection"
    }
    /// AppKit's words on macOS 27.2, by its localizations (its own table is
    /// not API).
    static let noSelectionWords = [
        "ar": "لا يوجد تحديد", "ca": "No hi ha res seleccionat", "cs": "Nic nevybráno", "da": "Intet valgt", "de": "Nichts ausgewählt",
        "el": "Καμία επιλογή", "en": "No Selection", "es": "Ningún elemento seleccionado", "fi": "Ei valintaa", "fr": "Aucune sélection",
        "he": "לא נבחר כלום", "hi": "कोई चयन नहीं", "hr": "Bez odabira", "hu": "Nincs kijelölés", "id": "Tidak Ada Pilihan",
        "it": "Nessuna selezione", "ja": "選択なし", "ko": "선택된 항목 없음", "ms": "Tiada Pilihan", "nl": "Geen selectie",
        "no": "Ingen markering", "pl": "brak zaznaczenia", "pt_BR": "Nada Selecionado", "pt_PT": "Nada selecionado",
        "ro": "Nu există nicio selecție", "ru": "Нет выбранного", "sk": "Žiadny výber", "sl": "Ni izbora", "sv": "Ingen markering",
        "th": "ไม่ได้เลือก", "tr": "Seçim Yok", "uk": "Немає вибраних елементів", "vi": "Không có Lựa chọn",
        "zh_CN": "未选择", "zh_TW": "沒有選取項目",
    ]

    /// The pane under the title bar and toolbar, or the whole of it under
    /// `viewport-fit=cover`, as the page's view is in its own.
    func pin(cover: Bool) {
        guard isViewLoaded else { return }
        NSLayoutConstraint.deactivate(pins)
        pins = contentPins(pane, in: view, cover: cover)
        NSLayoutConstraint.activate(pins)
    }

    /// Whether the pane says that nothing is selected: a split with no detail.
    func show(empty: Bool) {
        loadViewIfNeeded()
        if nothing.isHidden == empty { nothing.isHidden = !empty }
    }
    /// What the pane says while it shows no route.
    var saysNothing: String? { isViewLoaded && !nothing.isHidden ? nothing.stringValue : nil }
    func groundChanged() { if isViewLoaded { ground.sync() } }
}

/// `content` in `view` under the title bar and toolbar, or over the whole of it under `viewport-fit=cover`.
private func contentPins(_ content: NSView, in view: NSView, cover: Bool) -> [NSLayoutConstraint] {
    let safe = view.safeAreaLayoutGuide
    return [content.leadingAnchor.constraint(equalTo: cover ? view.leadingAnchor : safe.leadingAnchor),
            content.trailingAnchor.constraint(equalTo: cover ? view.trailingAnchor : safe.trailingAnchor),
            content.topAnchor.constraint(equalTo: cover ? view.topAnchor : safe.topAnchor),
            content.bottomAnchor.constraint(equalTo: cover ? view.bottomAnchor : safe.bottomAnchor)]
}

/// The page's ground, drawn as the page's own view draws it: a scroll
/// view's background. AppKit tints the window's background colour with
/// the desktop's there in Dark Mode, and not where a view fills with it
/// (measured: `#2c2a29` beside `#1e1e1e` on one Mac), so anything else
/// under the detail made its pane a darker ground than the list's.
/// `opaque`: the ground of a full-screen route's cover, which hides the
/// window under it where the page's own view draws no background.
final class SplitGround: NSScrollView {
    private weak var presenter: Presenter?
    private let requiresOpaqueGround: Bool

    init(presenter: Presenter, opaque: Bool = false) {
        self.presenter = presenter
        requiresOpaqueGround = opaque
        super.init(frame: .zero)
        // It scrolls nothing: no scroll area for VoiceOver to stop at.
        setAccessibilityElement(false)
        sync()
    }
    required init?(coder: NSCoder) { nil }

    func sync() {
        guard let presenter else { return }
        let color = requiresOpaqueGround ? presenter.opaqueGround : presenter.viewport.backgroundColor
        let draws = requiresOpaqueGround || presenter.viewport.drawsBackground
        if backgroundColor != color { backgroundColor = color }
        if drawsBackground != draws { drawsBackground = draws }
    }
}

/// The source list: one row a root tab.
final class SidebarList: NSViewController, NSTableViewDataSource, NSTableViewDelegate {
    private unowned let host: SidebarHost
    fileprivate let table = SidebarTable()
    private var scrollBottom: NSLayoutConstraint?
    private weak var pinnedFooter: NSView?
    private var rows: [SidebarRow] = []
    /// The row a click pressed, and that click's number: the table's action
    /// for the same click is not a second press.
    private var pressed: (row: Int, click: Int)?
    private var springActive: (sequence: Int, row: Int, id: UInt32, incarnation: UInt64, renewals: Int)?
    private weak var highlightedCell: SidebarCell?
    private var registeredTypes: [NSPasteboard.PasteboardType] = []

    init(host: SidebarHost) {
        self.host = host
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { nil }

    override func loadView() {
        let scroll = NSScrollView()
        let column = NSTableColumn(identifier: .init("tab"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
        table.headerView = nil
        table.style = .sourceList
        // The person's Sidebar icon size (System Settings ▸ Appearance).
        table.rowSizeStyle = .default
        table.allowsMultipleSelection = false
        table.allowsEmptySelection = true
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.action = #selector(clicked(_:))
        table.springList = self
        scroll.documentView = table
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        if #available(macOS 26, *) {
            view = scroll
        } else {
            view = NSView()
            scroll.translatesAutoresizingMaskIntoConstraints = false
            view.addSubview(scroll)
            let bottom = scroll.bottomAnchor.constraint(equalTo: view.bottomAnchor)
            scrollBottom = bottom
            NSLayoutConstraint.activate([scroll.topAnchor.constraint(equalTo: view.topAnchor),
                scroll.leadingAnchor.constraint(equalTo: view.leadingAnchor), scroll.trailingAnchor.constraint(equalTo: view.trailingAnchor), bottom])
        }
    }

    /// Before AppKit offered split item accessories, the sidebar pinned its footer below the scroller.
    func setFooter(_ pane: NSView?) {
        loadViewIfNeeded()
        pinnedFooter?.removeFromSuperview()
        pinnedFooter = pane
        scrollBottom?.isActive = pane == nil
        guard let pane, let scroll = table.enclosingScrollView else { return }
        pane.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(pane)
        NSLayoutConstraint.activate([pane.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            pane.trailingAnchor.constraint(equalTo: view.trailingAnchor), pane.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            scroll.bottomAnchor.constraint(equalTo: pane.topAnchor)])
    }

    func show(_ shown: SidebarHost.Shown) {
        loadViewIfNeeded()
        if rows != shown.rows {
            rows = shown.rows
            table.reloadData()
        }
        let selection = shown.selected.map { IndexSet(integer: $0) } ?? IndexSet()
        if table.selectedRowIndexes != selection { table.selectRowIndexes(selection, byExtendingSelection: false) }
        if table.accessibilityLabel() != shown.label { table.setAccessibilityLabel(shown.label) }
        syncDragTypes(host.presenterDragTypes)
    }

    func syncDragTypes(_ types: [NSPasteboard.PasteboardType]) {
        let wants = !types.isEmpty && rows.indices.contains { host.tabWantsDrag(at: $0) }
        let desired = wants ? types : []
        guard desired != registeredTypes else { return }
        registeredTypes = desired
        if desired.isEmpty { table.unregisterDraggedTypes() } else { table.registerForDraggedTypes(desired) }
    }

    // MARK: AppKit's drop and spring loading on sidebar rows (LLP 1094.002 D5)

    /// The authored tab behind the row under `point` (in window coordinates), or
    /// `nil` in a gap between rows, outside the table's visible rect, or while covered.
    func rowNode(atWindowPoint point: NSPoint) -> (row: Int, node: NodeView)? {
        guard !table.covered, !table.isHiddenOrHasHiddenAncestor else { return nil }
        let local = table.convert(point, from: nil)
        guard table.visibleRect.contains(local) else { return nil }
        let row = table.row(at: local)
        guard row >= 0 else { return nil }
        let cell = table.frameOfCell(atColumn: 0, row: row)
        guard local.y >= cell.minY, local.y <= cell.maxY else { return nil }
        guard let node = host.tabNode(at: row) else { return nil }
        return (row, node)
    }

    private func eligibleRow(for info: NSDraggingInfo) -> (row: Int, node: NodeView)? {
        guard let (row, node) = rowNode(atWindowPoint: info.draggingLocation),
              node.props["springload"] == "true",
              !node.disabled, !node.formDisabled, !node.inert else { return nil }
        if node.handlers.contains("drop"), !host.acceptsDrag(node, info) { return nil }
        return (row, node)
    }

    private func applySpringHighlight(_ level: NSSpringLoadingHighlight, row: Int? = nil) {
        if highlightedCell != nil {
            highlightedCell?.springLoadingHighlight = .none
            highlightedCell = nil
        }
        guard level != .none, let row,
              let cell = table.rowView(atRow: row, makeIfNecessary: false)?.view(atColumn: 0) as? SidebarCell else { return }
        cell.springLoadingHighlight = level
        highlightedCell = cell
    }

    func springLoadingUpdate(_ info: NSDraggingInfo) -> NSSpringLoadingOptions {
        let next = eligibleRow(for: info)
        let seq = info.draggingSequenceNumber
        if let prev = springActive, prev.sequence == seq,
           (prev.row != next?.row || prev.id != next?.node.id || prev.incarnation != next?.node.incarnation || prev.renewals != next?.node.renewals) {
            applySpringHighlight(.none)
            info.resetSpringLoading()
        }
        guard let next else {
            applySpringHighlight(.none)
            springActive = nil
            return []
        }
        springActive = (seq, next.row, next.node.id, next.node.incarnation, next.node.renewals)
        return .enabled
    }

    func springLoadingHighlightChanged(_ info: NSDraggingInfo) {
        guard let current = springActive, current.sequence == info.draggingSequenceNumber else {
            applySpringHighlight(.none)
            return
        }
        applySpringHighlight(info.springLoadingHighlight, row: current.row)
    }

    func springLoadingActivated(_ activated: Bool, _ info: NSDraggingInfo) {
        applySpringHighlight(.none)
        guard activated, let current = springActive, current.sequence == info.draggingSequenceNumber,
              let live = eligibleRow(for: info),
              live.row == current.row, live.node.id == current.id,
              live.node.incarnation == current.incarnation, live.node.renewals == current.renewals else { return }
        _ = host.press(row: live.row)
    }

    func springLoadingExited(_ info: NSDraggingInfo) {
        guard springActive?.sequence == info.draggingSequenceNumber else { return }
        applySpringHighlight(.none)
        springActive = nil
    }

    func springLoadingEnded(_ info: NSDraggingInfo) {
        guard springActive?.sequence == info.draggingSequenceNumber else { return }
        applySpringHighlight(.none)
        springActive = nil
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        SidebarCell(rows[row])
    }

    /// The table never selects a row by itself. A person's choice (a click,
    /// an arrow key, a typed letter) presses the row's authored tab, on the
    /// click's down or release as AppKit asks, and the app's answer selects
    /// the row in the batch that press makes.
    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool {
        let click = host.click(on: row, in: tableView)
        pressed = click.map { (row, $0.eventNumber) }
        host.press(row: row, click: click)
        return false
    }

    func tableView(_ tableView: NSTableView, typeSelectStringFor tableColumn: NSTableColumn?, row: Int) -> String? {
        rows.indices.contains(row) ? rows[row].face.title : nil
    }

    /// A click on a row: one on the selected row presses its tab again, as
    /// a tab bar's item does (the app pops that tab to its root).
    @objc private func clicked(_ sender: NSTableView) {
        let row = sender.clickedRow, down = pressed
        pressed = nil
        guard row >= 0 else { return }
        let click = host.click(on: row, in: sender)
        // Only a mouse event has a number: the click that already pressed, on its way down or up.
        if let down, down.row == row, let click, click.eventNumber == down.click { return }
        host.press(row: row, click: click)
    }
}

/// The split view, as AppKit's default one is made (vertical, a thin divider), which serves no accessibility
/// children while a full-screen route covers it and reports divider presses to its controller.
private final class SidebarSplitView: NSSplitView {
    var covered = false
    weak var splitOwner: ExactSidebarController?

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        splitOwner?.observeWindowMinimum(window)
    }
    override func mouseDown(with event: NSEvent) {
        if let splitOwner { splitOwner.trackSplitMouseDown(event) { super.mouseDown(with: event) } }
        else { super.mouseDown(with: event) }
    }

    override func accessibilityChildren() -> [Any]? { covered ? [] : super.accessibilityChildren() }
    override func accessibilityChildrenInNavigationOrder() -> [any NSAccessibilityElementProtocol]? {
        covered ? [] : super.accessibilityChildrenInNavigationOrder()
    }
}

/// The source list's table, which takes no keyboard while a full-screen route covers it,
/// resolves projected sidebar rows to their authored tabs for `FileDrag`, and passes
/// AppKit's drop and spring-loading callbacks to `FileDrag` and `SidebarList` (LLP 1094.002 D5).
private final class SidebarTable: NSTableView, NSSpringLoadingDestination, SidebarDragTarget {
    var covered = false
    weak var springList: SidebarList?

    func dragNode(atWindowPoint point: NSPoint) -> NodeView? {
        springList?.rowNode(atWindowPoint: point)?.node
    }

    override var acceptsFirstResponder: Bool { !covered && super.acceptsFirstResponder }
    override func becomeFirstResponder() -> Bool { !covered && super.becomeFirstResponder() }
    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { FileDrag.moved(self, sender) ?? [] }
    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation { FileDrag.moved(self, sender) ?? [] }
    override func draggingExited(_ sender: NSDraggingInfo?) { FileDrag.exited(self, sender) }
    override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool { FileDrag.prepare(self, sender) == true }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        if let result = FileDrag.perform(self, sender) { return result }
        FileDrag.unclaimedDrop(sender)
        return false
    }
    override func concludeDragOperation(_ sender: NSDraggingInfo?) {}
    override func draggingEnded(_ sender: NSDraggingInfo) {
        springList?.springLoadingEnded(sender)
        FileDrag.ended(sender)
    }

    func springLoadingEntered(_ draggingInfo: NSDraggingInfo) -> NSSpringLoadingOptions {
        springList?.springLoadingUpdate(draggingInfo) ?? []
    }
    func springLoadingUpdated(_ draggingInfo: NSDraggingInfo) -> NSSpringLoadingOptions {
        springList?.springLoadingUpdate(draggingInfo) ?? []
    }
    func springLoadingHighlightChanged(_ draggingInfo: NSDraggingInfo) {
        springList?.springLoadingHighlightChanged(draggingInfo)
    }
    func springLoadingActivated(_ activated: Bool, draggingInfo: NSDraggingInfo) {
        springList?.springLoadingActivated(activated, draggingInfo)
    }
    func springLoadingExited(_ draggingInfo: NSDraggingInfo) {
        springList?.springLoadingExited(draggingInfo)
    }
}

/// A sidebar row's title field when its spoken text differs from its drawn string
/// (for example, an `aria-hidden` inline run). Overrides `accessibilityValue` and
/// `accessibilityLabel` so VoiceOver never reads the hidden run.
private final class SidebarTitleField: NSTextField {
    var spokenTitle: String?
    override func accessibilityValue() -> String? { spokenTitle ?? super.accessibilityValue() }
    override func accessibilityLabel() -> String? { spokenTitle ?? super.accessibilityLabel() }
}

/// A row's badge cell: exposes the spoken count when it differs from the drawn title.
private final class SidebarBadgeCell: NSButtonCell {
    override func accessibilityAttributeValue(_ attribute: NSAccessibility.Attribute) -> Any? {
        if let badge = controlView as? SidebarBadge, let spoken = badge.spokenTitle,
           attribute == .title || attribute == .description {
            return spoken
        }
        return super.accessibilityAttributeValue(attribute)
    }
}

/// A row's badge: AppKit's own badge button, which draws a count in a
/// source list (secondary at rest, the selection's colour in a selected
/// row). It shows; it takes no click.
private final class SidebarBadge: NSButton {
    override class var cellClass: AnyClass? { get { SidebarBadgeCell.self } set {} }
    var spokenTitle: String?
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func accessibilityTitle() -> String? { spokenTitle ?? super.accessibilityTitle() }
    override func accessibilityLabel() -> String? { spokenTitle ?? super.accessibilityLabel() }
}

/// A row: the cell's own image view and text field, with no frame and no
/// constraint, so AppKit lays them out for the row size style, and a badge
/// at the trailing edge that the title stops before.
final class SidebarCell: NSTableCellView {
    private var badge: NSButton?
    var springLoadingHighlight: NSSpringLoadingHighlight = .none {
        didSet {
            guard springLoadingHighlight != oldValue else { return }
            updateSpringHighlight()
        }
    }
    private var springHighlightLayer: CALayer?
    private func updateSpringHighlight() {
        switch springLoadingHighlight {
        case .none:
            springHighlightLayer?.removeFromSuperlayer()
            springHighlightLayer = nil
        case .standard, .emphasized:
            wantsLayer = true
            guard let layer else { return }
            let h = springHighlightLayer ?? {
                let l = CALayer()
                l.cornerRadius = 6
                layer.insertSublayer(l, at: 0)
                springHighlightLayer = l
                return l
            }()
            h.frame = bounds
            let alpha: CGFloat = springLoadingHighlight == .emphasized ? 0.24 : 0.12
            effectiveAppearance.performAsCurrentDrawingAppearance {
                h.backgroundColor = NSColor.controlAccentColor.withAlphaComponent(alpha).cgColor
            }
        @unknown default:
            break
        }
    }

    init(_ row: SidebarRow) {
        super.init(frame: .zero)
        let title = SidebarTitleField(labelWithString: row.face.title)
        title.lineBreakMode = .byTruncatingTail
        title.isEnabled = !row.face.disabled
        if row.face.spokenTitle != row.face.title {
            if row.face.spokenTitle.isEmpty {
                title.setAccessibilityElement(false)
                title.setAccessibilityHidden(true)
            } else {
                title.spokenTitle = row.face.spokenTitle
                title.setAccessibilityLabel(row.face.spokenTitle)
            }
        }
        addSubview(title)
        textField = title
        if let name = row.face.base, let symbol = FaceSymbol.image(name) {
            let image = NSImageView(image: symbol)
            image.isEnabled = !row.face.disabled
            addSubview(image)
            imageView = image
        }
        if let count = row.face.badge {
            let badge = SidebarBadge(title: count, target: nil, action: nil)
            badge.bezelStyle = .badge
            badge.refusesFirstResponder = true
            if row.face.spokenBadge != count {
                if let spoken = row.face.spokenBadge, !spoken.isEmpty {
                    badge.spokenTitle = spoken
                    badge.setAccessibilityRole(.staticText)
                    badge.setAccessibilityLabel(spoken)
                } else {
                    badge.setAccessibilityElement(false)
                    badge.setAccessibilityHidden(true)
                }
            } else {
                badge.setAccessibilityRole(.staticText)
            }
            badge.translatesAutoresizingMaskIntoConstraints = false
            addSubview(badge)
            NSLayoutConstraint.activate([badge.trailingAnchor.constraint(equalTo: trailingAnchor), badge.centerYAnchor.constraint(equalTo: centerYAnchor)])
            self.badge = badge
        }
        setAccessibilityIdentifier(row.testId)
        // `aria-disabled` reads as disabled and still presses; `disabled` does neither.
        if row.face.disabled || row.face.accessibilityDisabled { setAccessibilityEnabled(false) }
    }
    required init?(coder: NSCoder) { nil }

    override func layout() {
        super.layout()
        // AppKit gives the title the cell's width: it ends where the badge begins.
        if let title = textField, let badge, title.frame.maxX > badge.frame.minX {
            title.frame.size.width = max(0, badge.frame.minX - title.frame.minX)
        }
    }
}
#endif
