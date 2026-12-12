// @ref LLP 1115.002 D4 — a list and its detail are a split view. Where a
// stack's root route holds a list whose rows push (the runner's rule,
// `Runner::stack_split`, shared by every host that splits), a hand-built
// Mac window shows the list and the detail side by side: an
// `NSSplitViewController` whose divider, minimums and narrowing are
// AppKit's. On the Mac it is so at every window width (measured, D4): the
// window stops narrowing instead.
//
// **Which view is which pane.** The page's view is the list's column: the
// root route fills it as it filled the window, and the page narrows to the
// column as it narrows beside a sidebar. The stack's routes above the list,
// up to its first sheet, live in the detail's pane: each is a subtree of
// the one session laid out in a containing block the pane's size
// (`BlockHost`, D8.2), so nothing about a route changes but the box it is
// laid out in. The pane shows the top one. With none it shows the box the
// root route marks `navigationSplit="placeholder"` (LLP 1116.006 D2), as
// the web's shell does, or else says so in AppKit's words.
//
// **A row of the list draws no disclosure chevron** (D5): a table's row
// draws none in its cell (TableInkMac.swift), and a painted list's row (the
// grouped form, D6) draws none while its list is the list's column.
//
// **What a row's detail is.** A route some row of the list links to is
// that row's detail (the rule names the pairs), and so is one that came
// while a table's row was being pressed. The topmost such route at or under
// the one shown is where the pane begins: nothing leads Back from it, as a
// hand-built split's detail has no Back, and its row is the list's selected
// row. A route pushed from inside the detail is above it, and the window's
// Back leads from that (BackMac.swift, at the bar's leading end).
// A detail no row owns takes the list's first current press (`aria-current`
// other than empty or `false`), read again as the list changes.
//
// **The selected row looks selected.** A table's is AppKit's selection. A
// painted list's row is drawn as an inset table draws its selected row
// (`drawSelection`, TableInkMac.swift): emphasized while the window is key
// and the keyboard is in the list or nowhere else in the window, as a
// table that is first responder; what Exact paints in it takes the
// selected item's ink then, as in a table's cell.
//
// This host says whether a split is wanted and what it shows. The window's
// owner composes it (`ExactSidebarController`, SidebarViewsMac.swift), as
// it composes the sidebar: a view mounted in someone else's window claims
// no chrome, and its stack pushes as before. Under the agent's own chrome
// the stack pushes too, and `--chrome platform` shows the split.
#if os(macOS)
import AppKit
import ExactKit

final class SplitHost {
    private unowned let presenter: Presenter
    init(_ presenter: Presenter) { self.presenter = presenter }

    /// Whose the window is where two headers are in view (LLP 1115.002 §5
    /// Q10, settled 2026-11-12), as SwiftUI's split measured: in two
    /// columns the detail's, as System Settings titles the window with the
    /// pane shown, its heading and subtitle the window's and the list's the
    /// first lines of its column; beside a sidebar, in three, the list's, as
    /// Mail's and SwiftUI's three columns are, the detail's heading the
    /// first line of its pane. With no detail shown the list owns it. Nil is
    /// that rule; true or false fixes one reading, for a comparison. Either
    /// way each header's buttons are over its own column
    /// (`splitHeaderRoutes`, HeaderMac.swift; `WindowToolbarHost.present`).
    var listOwnsWindow: Bool? = nil { didSet { if listOwnsWindow != oldValue { sync() } } }
    /// Whether the list owns the window now, by `listOwnsWindow`'s rule.
    var listOwns: Bool { listOwnsWindow ?? (controller?.hasSidebar == true || shown?.middle != nil) }
    /// A stack that pushes, not a split: the driver's own chrome (`--chrome
    /// agent`), as it paints the header, the tablist and a list's rows. A
    /// test of the pushed stack says so.
    var painted = ExactEnv.authoredChrome { didSet { if painted != oldValue { sync() } } }

    /// What the selected stack of the first navigation root shows as a
    /// list beside its detail (two columns, or primary + middle + detail in three).
    struct Shown {
        let root: NodeView
        /// The stack's root route: the primary/list column.
        let list: NodeView
        /// Whether this stack qualifies for a three-column split (`Runner::stack_split_triple`, LLP 1127 D1).
        let triple: Bool
        /// The primary column's list whose row pushes; nil where only the root
        /// route's ask (its `navigationSplit` or its placeholder box) splits.
        let table: UInt32?
        /// The primary column's width as `navigationSplit` names it.
        let width: CGFloat?
        /// The mounted middle column route (`P[1]` when `Runner::stack_split_middle` holds); nil in two columns.
        let middle: NodeView?
        /// The middle column's list whose row pushes, when mounted.
        let middleTable: UInt32?
        /// The middle column's width as its `navigationSplit` names it.
        let middleWidth: CGFloat?
        /// The middle list's owning or current row for `detail`.
        let middleRow: UInt32?
        /// The middle list's owning item key, kept across row reuse (`renew`).
        let middleItem: SplitItem?
        /// The route `middleRow` owns, or nil where no row owns `detail`.
        let middleOwner: UInt32?
        /// The active column's placeholder box, which the detail pane shows while
        /// nothing is selected (LLP 1127 D1).
        let placeholder: UInt32?
        /// The detail pane's routes: `routes[2..<end]` with a middle column, else `routes[1..<end]`.
        let routes: [NodeView]
        /// The route the detail pane shows; nil with none.
        let detail: NodeView?
        /// Where in the stack the detail pane begins: the topmost route at or
        /// under the one shown that is a row's detail, else the pane's first route.
        let base: Int
        /// The primary list's owning row press, else its current press for a selection no row owns.
        let row: UInt32?
        /// The primary list's owning item key, kept across row reuse (`renew`).
        let item: SplitItem?
        /// The route `row` owns, by its press or its link, or owned before the list rebound the row's view to
        /// another item (LLP 1078). nil where no row owns the selection.
        let owner: UInt32?
    }
    private(set) var shown: Shown?
    private var inspector: RouteInspector?
    /// A `navigationPresentation="modal" navigationInspector=true` route projected into AppKit's trailing inspector column (LLP 1127 D14).
    private(set) weak var presentedInspector: NodeView?
    /// That inspector route while the window's split view controller holds this session.
    var activeInspectorRoute: NodeView? { capable ? presentedInspector : nil }
    /// The selected stack's first route, which projects the page's split item (LLP 1123 D15); nil
    /// while that route is a sheet or there is no stack.
    private(set) weak var pageRoute: NodeView?
    /// The detail pane's first route, which projects the detail's split item; nil while nothing splits.
    var detailBase: NodeView? {
        shown.flatMap {
            let offset = $0.middle == nil ? 1 : 2
            return $0.routes.indices.contains($0.base - offset) ? $0.routes[$0.base - offset] : nil
        }
    }
    var hasInspector: Bool { controller?.inspectorNode != nil && capable }
    /// Whether a window shows the split: the stack splits, and the window's
    /// owner composed a controller that holds this session's view.
    var active: Bool { shown != nil && capable }
    /// Whether the session's document spans more of the window than the page's view: beside a detail or an
    /// inspector, or under a full-screen route's cover.
    var agentSpansWindow: Bool { active || hasInspector || cover.pane != nil }
    /// The window's content then, else the page's view.
    var agentRoot: NSView { agentSpansWindow ? controller?.view ?? presenter.viewport : presenter.viewport }
    /// Captures keep the layout/pointer origin at the page's clip, and
    /// extend across the detail rather than including the window's chrome.
    var agentCaptureArea: CGRect {
        let root = agentRoot
        guard agentSpansWindow else { return CGRect(origin: .zero, size: root.bounds.size) }
        let clip = presenter.viewport.contentView, rect = root.convert(clip.bounds, from: clip)
        let x = rect.minX - root.bounds.minX
        let y = root.isFlipped ? rect.minY - root.bounds.minY : root.bounds.maxY - rect.maxY
        return CGRect(x: x, y: y, width: root.bounds.width - x, height: clip.bounds.height)
    }
    private var capable: Bool { controller?.holds(presenter) == true }
    private var cover: RouteCover { presenter.navigationHost.cover }
    /// Whether the window's owner should compose a controller: a stack of
    /// this session has split. It stays wanted while the session runs, so a
    /// tab whose stack pushes only collapses the detail's pane.
    private(set) var wanted = false
    /// The window's owner hears when `wanted` changes, after the batch.
    var onWanted: (() -> Void)?
    private(set) weak var controller: ExactSidebarController?
    /// In-memory list and middle widths chosen in a window: survive controller replacement without persisting, clear on close.
    private weak var listWidthWindow: NSWindow?
    private var listWidthChoice: (width: CGFloat, close: NSObjectProtocol)?
    private weak var middleWidthWindow: NSWindow?
    private var middleWidthChoice: (width: CGFloat, close: NSObjectProtocol)?
    deinit {
        clearWindowListWidth()
        clearWindowMiddleWidth()
    }
    private func clearWindowListWidth() {
        listWidthChoice.map { NotificationCenter.default.removeObserver($0.close) }
        (listWidthWindow, listWidthChoice) = (nil, nil)
    }
    private func clearWindowMiddleWidth() {
        middleWidthChoice.map { NotificationCenter.default.removeObserver($0.close) }
        (middleWidthWindow, middleWidthChoice) = (nil, nil)
    }
    func windowListWidth(in window: NSWindow) -> CGFloat? { listWidthWindow === window ? listWidthChoice?.width : nil }
    func setWindowListWidth(_ width: CGFloat?, in window: NSWindow) {
        if width != nil || listWidthWindow === window || listWidthWindow == nil { clearWindowListWidth() }
        guard let width else { return }
        let close = NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: window, queue: nil) { [weak self] _ in self?.clearWindowListWidth() }
        (listWidthWindow, listWidthChoice) = (window, (width, close))
    }
    func windowMiddleWidth(in window: NSWindow) -> CGFloat? { middleWidthWindow === window ? middleWidthChoice?.width : nil }
    func setWindowMiddleWidth(_ width: CGFloat?, in window: NSWindow) {
        if width != nil || middleWidthWindow === window || middleWidthWindow == nil { clearWindowMiddleWidth() }
        guard let width else { return }
        let close = NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: window, queue: nil) { [weak self] _ in self?.clearWindowMiddleWidth() }
        (middleWidthWindow, middleWidthChoice) = (window, (width, close))
    }

    /// Each root route's prior list: the runner decides whether it may keep
    /// its column with no actionable rows, including static empty content.
    private var kept: [UInt32: UInt32] = [:]
    /// The split rule the last applied batch carried (`Batch.split`), so
    /// main does not wait on the owner to read it (LLP 1072 T2).
    private var heardSplit: HeardSplit?
    /// Each route that is a row's detail, with that row's press, the
    /// route's location when it became so and the list the row was in,
    /// whose split alone it counts in. A route that moved since is still
    /// where its stack's pane begins, with no row. `recycled`: the press's row
    /// was rebound to another item, so its route keeps the press, which marks
    /// no row and leaves none to the app's current one.
    private struct RowOwner {
        var row: UInt32?
        var item: SplitItem?
        var at: String?
        var list: UInt32?
        var recycled: Bool
    }
    private var rowOf: [UInt32: RowOwner] = [:]
    /// The routes read as some pane's so far: one that comes as a row is
    /// pressed is that row's.
    private var seen = Set<UInt32>()
    /// The press of a row that made the batch being applied (`Batch.splitPress`),
    /// which `read` takes once: a route that comes with it is that row's, the
    /// row nil where the batch rebinds the row's view to another item.
    private var heardPress: (press: SplitPress, row: UInt32?)?
    private enum Pane { case middle, detail }
    /// The routes hosted in the middle and detail panes, each with its stack's root route and pane kind.
    private var held: [UInt32: (route: NodeView, list: UInt32, pane: Pane)] = [:]
    /// The stacks that split no longer: their routes go back to the page.
    private var ended = Set<UInt32>()
    private var lastPrimaryTarget: UInt32?
    private var lastDetail: UInt32?
    private weak var groundList: NodeView?
    private var queued = false
    /// The root route's own placeholder while the pane shows it.
    private weak var placeholder: NodeView?
    /// The painted lists whose chevrons are not drawn, and whether their rows
    /// may have changed since they were looked at (`NavigationHost.sync`).
    private var veiled: [NodeView] = []
    var rowsChanged = true
    /// A commit restyled or moved the placeholder the pane shows (a margin
    /// or an inset changes its frame and sends no style): its shown style
    /// is asked for again (`Runner::show_split_placeholder`).
    private var placeholderRestyled = false
    func restyled(_ id: UInt32) { if id == placeholder?.id { placeholderRestyled = true } }
    /// The painted list's row drawn selected, and whether it is drawn
    /// emphasized (`mark`).
    private weak var marked: NodeView?
    private var markEmphasized = false
    private let markLayer = RowSelectionLayer()
    /// The rows whose separators are not drawn beside the marked row.
    private let unseparated = NSHashTable<NodeView>.weakObjects()
    /// The marked row's window, heard for its key state and its first responder.
    private var markWindow: MarkWindow?
    /// The painted list's selected row while it is drawn emphasized: what
    /// is painted in it takes the selected item's ink (`inEmphasizedRow`).
    var emphasizedRow: NodeView? { markEmphasized ? marked : nil }

    /// Whether `route` is in the detail's pane or the cover: out of its tabpanel's
    /// views, so what hides and inerts the panel must reach it by name.
    func holds(_ route: NodeView) -> Bool { held[route.id]?.route === route || cover.holds(route) }
    /// The cover takes a route this pane held (a mounted detail that became full-screen): its block and its
    /// authored parent go with it, and the pane shows it again when the cover gives it back.
    func yieldToCover(_ route: NodeView) {
        if held[route.id]?.route === route { held[route.id] = nil }
    }
    /// An exit ended, the route's own or an ancestor's: the route can now leave the window.
    func retire(_ route: NodeView) {
        if cover.holds(route) { cover.retire(route); return }
        guard held[route.id]?.route === route else { return }
        held[route.id] = nil
        presenter.blocks.release(route)
        schedule()
    }
    /// Where in its stack the selected route's Back stops: the pane's first
    /// route, which has none (BackMac.swift). Zero for a stack that pushes.
    var base: Int { active ? shown?.base ?? 0 : 0 }

    func attach(_ controller: ExactSidebarController) {
        self.controller = controller
        sync()
    }
    func detach(_ controller: ExactSidebarController) {
        guard self.controller === controller else { return }
        controller.showInspector(nil, node: nil)
        self.controller = nil
        cover.detach()
        sync()
    }
    /// Read and present again with no batch: a controller came or went, or
    /// entered its window.
    func sync() {
        presenter.navigationHost.resync()
        // With no batch to run them, the passes that read what the window shows.
        presenter.afterBatch { [weak presenter] in presenter?.toolbar.sync(); presenter?.shortcuts.sync() }
    }
    private var paneState: [UInt32] {
        held.keys.sorted() + [shown?.middle?.id ?? 0, controller?.inspectorNode?.id ?? 0, placeholder?.id ?? 0, controller?.view.window == nil ? 0 : 1, active ? 1 : 0]
    }
    /// The node children `home` holds with the panes' nodes back in their
    /// authored places among them: the page's Tab order goes through the
    /// middle and detail panes where their routes were written, after the list,
    /// and through the sidebar's footer. A route in a sheet's window is a Tab
    /// loop of its own, and stays out.
    func authored(_ mounted: [NodeView], in home: NSView) -> [NodeView] {
        let footer = controller?.footer
        guard !held.isEmpty || placeholder != nil || hasInspector || cover.pane != nil || footer != nil else { return mounted }
        return presenter.blocks.authored(mounted, in: home).filter { node in
            mounted.contains { $0 === node } || holds(node) || node === placeholder || node === controller?.inspectorNode || node === footer
        }
    }
    /// The cover, the middle and detail panes, the inspector's and the sidebar's footer: each holds subtrees out of their
    /// authored parents' views.
    var liftedPanes: [NSView] {
        [cover.pane, liftedMiddlePane, liftedDetailPane, controller?.inspectorPane, controller?.footerPane].compactMap { $0 }
    }
    private var liftedMiddlePane: NSView? {
        ((active && shown?.middle != nil) || held.values.contains(where: { $0.pane == .middle })) ? controller?.middlePane : nil
    }
    private var liftedDetailPane: NSView? {
        (active || held.values.contains(where: { $0.pane == .detail })) ? detailPane : nil
    }
    func isLiftedPane(_ view: BlockView) -> Bool {
        view === cover.pane || view === liftedMiddlePane || view === liftedDetailPane || view === controller?.inspectorPane || view === controller?.footerPane
    }
    var blockingCoverPane: BlockView? { cover.blockingPane }
    func coverGround(under view: NSView) -> Bool? { cover.ground(under: view) }
    /// The pane that holds `view`, which owns its popover layer and menu bounds.
    func pane(holding view: NSView?) -> NSView? {
        guard let view else { return nil }
        return [cover.pane, liftedMiddlePane, liftedDetailPane, controller?.inspectorPane].compactMap { $0 }
            .first { view.isDescendant(of: $0) }
    }
    /// Whether the keyboard is in one of those panes: `view` is in it.
    func holdsFocus(_ view: NSView?) -> Bool { pane(holding: view) != nil }

    /// A restart: every view goes, the pane's routes with them, and the new
    /// runner knows no block.
    func reset() {
        inspector = nil
        presentedInspector = nil
        pageRoute = nil
        controller?.showInspector(nil, node: nil)
        for entry in held.values { entry.route.removeFromSuperview() }
        placeholder?.removeFromSuperview()
        held.removeAll(); rowOf.removeAll(); seen.removeAll(); kept.removeAll(); ended.removeAll()
        heardSplit = nil
        shown = nil; heardPress = nil; lastPrimaryTarget = nil; lastDetail = nil; selected = nil; selectedMiddle = nil
        placeholder = nil; veiled = []
        groundList = nil; placeholderRestyled = false; queued = false
        mark(nil)
        controller?.split(false, width: nil, empty: false)
    }

    private static func sheet(_ route: NodeView) -> Bool { NavigationRules.presents(route.props["navigationPresentation"]) }

    private func inspectorRoute(in routes: [NodeView], selected: Int, splits: Bool, triple: Bool, hasMiddle: Bool) -> NodeView? {
        guard !painted, capable || onWanted != nil, selected > 0, routes.indices.contains(selected) else { return nil }
        let route = routes[selected]
        guard route.props["navigationPresentation"] == "modal",
              route.props["navigationInspector"] == "true",
              !routes[..<selected].contains(where: Self.sheet) else { return nil }
        // Narrow windows that cannot fit the active split columns plus a 260 pt inspector fall back to a modal sheet.
        if let controller, capable, controller.inspectorNode !== route,
           !controller.canFitInspector(minWidth: 260, splits: splits, triple: triple, hasMiddle: hasMiddle) {
            return nil
        }
        return route
    }

    /// A batch's split rule (`Batch.split`), as navigation projects it: the
    /// newest the runtime made is the one main keeps (LLP 1072 T2). The batch's
    /// row press is heard with it.
    func hearSplit(_ batch: Batch) {
        // A view the batch rebinds to another list item (`renew`, LLP 1078) is no longer the row a press picked: its
        // association keeps the route's place in the pane, with no row, as the batch's own press does
        let renewed = Set(batch.ops.lazy.filter { $0.op == .renew }.compactMap(\.nodeID))
        for (route, entry) in rowOf where entry.row.map(renewed.contains) == true {
            rowOf[route] = RowOwner(row: nil, item: entry.item, at: entry.at, list: entry.list, recycled: true)
        }
        if case .row(let table, _, let row, let owner?)? = selected, renewed.contains(row) { selected = .rebound(table: table, of: owner) }
        if case .row(let table, _, let row, let owner?)? = selectedMiddle, renewed.contains(row) { selectedMiddle = .rebound(table: table, of: owner) }
        heardPress = batch.splitPress.map { ($0, renewed.contains($0.row) ? nil : $0.row) }
        guard let read = batch.split, read.sequence > heardSplit?.read.sequence ?? 0 else { return }
        heardSplit = heardSplit?.read.json == read.json ? heardSplit.map { HeardSplit(read, rule: $0.rule) } : HeardSplit(read)
    }

    /// The runner's rule for `list`, from the last applied batch that could
    /// change it (`Batch.split`), so main does not wait on the owner for it
    /// (LLP 1072 T2), so the pane shows what the applied views show. A stack no
    /// batch has answered for yet (a new root route or retained list) asks the
    /// runner, whose newest tree can run ahead of the views while a batch
    /// waits; later batches carry it.
    private func ask(_ list: NodeView) -> StackSplit? {
        guard let session = presenter.session else { return nil }
        let retained = kept[list.id] ?? 0
        let answer: StackSplit?
        if let heard = heardSplit, heard.read.view == list.id,
                  heard.read.retained == retained || (retained != 0 && heard.rule?.list == retained) || (retained == 0 && heard.rule == nil) {
            answer = heard.rule
        } else {
            guard let read = session.runtime.on(busy: nil, {
                session.runtime.readSplit(list.id, retained: retained, sequence: session.runtime.sequence.newest)
            }) else { return nil }
            heardSplit = HeardSplit(read)
            answer = heardSplit?.rule
        }
        let nextRetained = answer?.list ?? 0
        kept[list.id] = answer?.list
        if let heard = heardSplit, heard.read.view == list.id, nextRetained != heard.read.retained {
            session.runtime.retainSplit(list.id, from: heard.read.retained, to: nextRetained)
        }
        return answer
    }

    /// Each batch, inside the navigation's pass, which gates the routes by
    /// the answer: what the selected stack of the first root shows.
    /// `routes` is that stack and `selected` the route its root shows.
    func read(root: NodeView, routes: [NodeView], selected: Int) {
        defer { schedule() }
        pageRoute = routes.first.flatMap { Self.sheet($0) ? nil : $0 }
        let list = routes.first
        let rule: StackSplit? = (!painted && list != nil && routes.indices.contains(selected) && !Self.sheet(list!)) ? ask(list!) : nil
        let end = routes.indices.dropFirst().first { Self.sheet(routes[$0]) } ?? routes.count
        let middleRule = rule.flatMap { r in r.triple && end > 1 && r.middleSplit?.route == routes[1].id ? r.middleSplit : nil }
        presentedInspector = inspectorRoute(in: routes, selected: selected, splits: rule != nil,
                                            triple: rule?.triple == true, hasMiddle: middleRule != nil)
        let page = routes.prefix(max(0, selected + 1)).prefix(while: { !Self.sheet($0) }).last
        if let route = presentedInspector {
            inspector = RouteInspector(route: route.id, view: route.id, width: 320, minimum: 260, maximum: 480)
        } else {
            inspector = painted ? nil : page.flatMap { presenter.routeInspectors[$0.id] }
        }
        if inspector != nil { wantController() }
        guard let list, let rule else {
            if let list, held.values.contains(where: { $0.list == list.id }) { ended.insert(list.id) }
            shown = nil
            self.selected = nil
            self.selectedMiddle = nil
            return
        }
        ended.remove(list.id)
        let top = min(selected, end - 1)
        let middle = middleRule != nil ? routes[1] : nil
        let detailStart = middle != nil ? 2 : 1
        let pane = detailStart < end ? Array(routes[detailStart..<end]) : []
        let detail = top >= detailStart ? routes[top] : nil
        func tableItem(_ row: UInt32?, in listID: UInt32?) -> SplitItem? {
            guard let row, let listID else { return nil }
            return presenter.tables.feeds[listID]?.selectionItem(forPress: row)
        }
        for (route, row) in rule.rows {
            rowOf[route] = RowOwner(row: row, item: tableItem(row, in: rule.list) ?? rowOf[route]?.item, at: rule.locations[route], list: rule.list, recycled: false)
        }
        if let middleRule {
            for (route, row) in middleRule.rows {
                rowOf[route] = RowOwner(row: row, item: tableItem(row, in: middleRule.list) ?? rowOf[route]?.item, at: middleRule.locations[route], list: middleRule.list, recycled: false)
            }
        }
        // A route that comes, or stands, with a row's press of either split list is that row's, where the press writes
        // the router: a row that only acts (a refresh) leaves the selection's row as it was.
        let press = heardPress
        heardPress = nil
        if let press, press.press.list == rule.list {
            if press.press.writesRouter == false { self.selected = nil }
            let target = middle ?? (top == selected ? detail : nil)
            if press.press.writesRouter != false, let target, (middle != nil || top == selected),
               !seen.contains(target.id) || rule.rows[target.id] == nil {
                let row = rule.rows[target.id] ?? press.row
                let item = tableItem(row, in: press.press.list) ?? press.press.item
                rowOf[target.id] = RowOwner(row: row, item: item, at: rule.locations[target.id], list: press.press.list, recycled: row == nil)
            }
        } else if let press, let middleRule, press.press.list == middleRule.list {
            if press.press.writesRouter == false { self.selectedMiddle = nil }
            if press.press.writesRouter != false, let detail, top == selected,
               !seen.contains(detail.id) || middleRule.rows[detail.id] == nil {
                let row = middleRule.rows[detail.id] ?? press.row
                let item = tableItem(row, in: press.press.list) ?? press.press.item
                rowOf[detail.id] = RowOwner(row: row, item: item, at: middleRule.locations[detail.id], list: press.press.list, recycled: row == nil)
            }
        }
        // One that has moved since (`replace` keeps a route's id) to where no row's press or link took it
        // keeps its place in the pane and loses its row association (LLP 1127 D3).
        for (route, entry) in rowOf where entry.row != nil || entry.recycled {
            if let at = entry.at, let now = middleRule?.locations[route] ?? rule.locations[route], now != at {
                rowOf[route] = RowOwner(row: nil, item: nil, at: now, list: entry.list, recycled: false)
            }
        }
        seen.formUnion(routes[1..<end].map(\.id))
        // Only an association made in each list counts: another list that becomes a split's has its own rows.
        func ours(_ route: UInt32, in listID: UInt32?) -> RowOwner? {
            rowOf[route].flatMap { $0.list == listID ? $0 : nil }
        }
        let primaryBase: Int
        if middle != nil {
            primaryBase = 1
        } else {
            primaryBase = top >= 1 ? stride(from: top, through: 1, by: -1).first { ours(routes[$0].id, in: rule.list) != nil } ?? 1 : 1
        }
        let primaryOwner = top >= 1 ? ours(routes[primaryBase].id, in: rule.list) : nil
        let primaryHasTarget = middle != nil || detail != nil
        let primaryCurrent = primaryHasTarget && primaryOwner?.row == nil && primaryOwner?.recycled != true ? rule.current : nil
        let base: Int
        let middleOwner: RowOwner?
        let middleCurrent: UInt32?
        if let middleRule {
            base = top >= 2 ? stride(from: top, through: 2, by: -1).first { ours(routes[$0].id, in: middleRule.list) != nil } ?? 2 : 2
            middleOwner = top >= 2 ? ours(routes[base].id, in: middleRule.list) : nil
            middleCurrent = detail != nil && middleOwner?.row == nil && middleOwner?.recycled != true ? middleRule.current : nil
        } else {
            base = primaryBase
            middleOwner = nil
            middleCurrent = nil
        }
        let placeholderID = middleRule != nil ? middleRule?.placeholder : rule.placeholder
        shown = Shown(root: root, list: list, triple: rule.triple, table: rule.list, width: rule.width.map { CGFloat($0) },
                      middle: middle, middleTable: middleRule?.list, middleWidth: middleRule?.width.map { CGFloat($0) },
                      middleRow: middleOwner?.row ?? middleCurrent, middleItem: middleOwner?.item,
                      middleOwner: middleOwner.flatMap { $0.row != nil || $0.recycled ? routes[base].id : nil },
                      placeholder: placeholderID, routes: pane, detail: detail, base: base,
                      row: primaryOwner?.row ?? primaryCurrent, item: primaryOwner?.item,
                      owner: primaryOwner.flatMap { $0.row != nil || $0.recycled ? routes[primaryBase].id : nil })
        wantController()
    }

    private func wantController() {
        guard !wanted else { return }
        wanted = true
        presenter.afterBatch { [weak self] in self?.onWanted?() }
    }

    /// No navigation root, or no stack its key names: nothing splits.
    func readNone() {
        inspector = nil
        presentedInspector = nil
        pageRoute = nil
        shown = nil
        selected = nil
        selectedMiddle = nil
        schedule()
    }

    private func schedule() {
        guard !queued else { return }
        queued = true
        // After the batch: a route moves between views, and the kernel is told its block.
        presenter.afterBatch { [weak self] in self?.present() }
    }

    /// Show what was read, where a controller holds this session's view:
    /// the pane beside the list's column, each of the pane's routes in it
    /// and laid out at its size, and the list's selected row.
    private func present() {
        queued = false
        // The pane's routes, its placeholder and whether it splits: what the window's bar reads of it
        // (its beside header's buttons, the divider's separator). A change is presented with no batch.
        let before = paneState
        let aside = capable ? (presentedInspector ?? inspector.flatMap { presenter.views[$0.view] }) : nil
        controller?.showInspector(inspector, node: aside, routeDriven: presentedInspector != nil)
        defer { controller?.applyItemControls() }
        // A painted popover goes where its invoker now is: the pane or the page.
        defer {
            presenter.menus.layout()
            if paneState != before { presenter.toolbar.sync(); presenter.shortcuts.sync() }
        }
        for (id, entry) in held where presenter.views[id] !== entry.route && !presenter.isLeaving(entry.route) {
            held[id] = nil
            presenter.blocks.release(entry.route)
        }
        rowOf = rowOf.filter { presenter.views[$0.key] != nil }
        seen = seen.filter { presenter.views[$0] != nil }
        let splitTables: Set<UInt32> = controller != nil && capable ? Set([shown?.table, shown?.middleTable].compactMap { $0 }) : []
        presenter.tables.setSplitLists(splitTables)
        guard let controller, capable else {
            release { _ in true }
            showPlaceholder(nil); veil([]); mark(nil)
            groundList?.sheetGroundChanged(); groundList = nil
            lastPrimaryTarget = nil; lastDetail = nil
            return
        }
        release { ended.contains($0) }
        ended.removeAll()
        guard let shown else {
            showPlaceholder(nil); veil([]); mark(nil)
            if !held.values.contains(where: { presenter.isLeaving($0.route) }) { controller.split(false, width: nil, empty: false) }
            groundList?.sheetGroundChanged(); groundList = nil
            lastPrimaryTarget = nil; lastDetail = nil
            return
        }
        // Release any stale middle-pane route before updating split items so it returns cleanly to the page.
        for (id, entry) in held where entry.pane == .middle && entry.route !== shown.middle && !presenter.isLeaving(entry.route) {
            held[id] = nil
            presenter.blocks.release(entry.route)
            entry.route.sheetGroundChanged()
            presenter.keyViewLoopStale = true
        }
        let own = shown.detail == nil ? shown.placeholder.flatMap { presenter.views[$0] } : nil
        controller.split(true, triple: shown.triple, width: shown.width, middle: shown.middle != nil,
                         middleWidth: shown.middleWidth, empty: shown.detail == nil && own == nil)
        if groundList !== shown.list {
            groundList = shown.list
            shown.list.sheetGroundChanged()
        }
        let fullscreen = presenter.navigationHost.hasFullscreen
        let sheeted = !presenter.navigationHost.sheets.isEmpty || presenter.navigationHost.paintedModal != nil
        if let middle = shown.middle, presenter.views[middle.id] === middle {
            let middlePane = controller.middlePane
            middlePane.sizeChanged = { [weak self] size in self?.resizedMiddle(size) }
            middlePane.positionChanged = { [weak self, weak middlePane] in
                if let middlePane { self?.resizedMiddle(middlePane.bounds.size) }
            }
            if middlePane.pointerTracking == nil {
                middlePane.pointerTracking = { [weak presenter] event in
                    if event.window?.isKeyWindow == true || event.type == .mouseExited { presenter?.trackPointer(event) }
                }
            }
            if held[middle.id]?.route !== middle || held[middle.id]?.pane != .middle {
                if held[middle.id] != nil { presenter.blocks.release(middle) }
                held[middle.id] = (middle, shown.list.id, .middle)
                presenter.blocks.show(middle, in: middlePane, block: .size(middlePane.bounds.size), placement: placement(of: middle, in: middlePane))
                middle.sheetGroundChanged()
                presenter.keyViewLoopStale = true
            }
            let middleShown: BlockShown = fullscreen ? .hidden
                : sheeted ? .under
                : (shown.detail != nil || presentedInspector != nil) ? .beside : .inStack
            presenter.blocks.setShown(middle, middleShown)
        }
        let pane = controller.detailPane
        pane.sizeChanged = { [weak self] size in self?.resized(size) }
        pane.positionChanged = { [weak self, weak pane] in
            if let pane { self?.resized(pane.bounds.size) }
        }
        // The pointer over the pane hovers what is under it, as over the page: in the key window (LLP 1115.000 D7.9).
        if pane.pointerTracking == nil {
            pane.pointerTracking = { [weak presenter] event in
                if event.window?.isKeyWindow == true || event.type == .mouseExited { presenter?.trackPointer(event) }
            }
        }
        for route in shown.routes where (held[route.id]?.route !== route || held[route.id]?.pane != .detail) && presenter.views[route.id] === route {
            if held[route.id] != nil { presenter.blocks.release(route) }
            held[route.id] = (route, shown.list.id, .detail)
            presenter.blocks.show(route, in: pane, block: .size(pane.bounds.size), placement: placement(of: route, in: pane))
            route.sheetGroundChanged()
            presenter.keyViewLoopStale = true
        }
        for route in shown.routes where held[route.id]?.pane == .detail {
            let detailShown: BlockShown = (route === shown.detail && presentedInspector != nil && !fullscreen && !sheeted) ? .beside : .inStack
            presenter.blocks.setShown(route, detailShown)
        }
        showPlaceholder(own, in: pane)
        select(shown)
        let paintedLists = [shown.table, shown.middleTable].compactMap { id -> NodeView? in
            guard let id, presenter.tables.feeds[id] == nil else { return nil }
            return presenter.views[id]
        }
        veil(paintedLists)
        let primaryTarget = shown.middle ?? shown.detail
        let primaryPainted = shown.table.flatMap { id in paintedLists.first { $0.id == id } }
        mark(primaryTarget == nil ? nil : primaryPainted.flatMap { Self.marksRows($0) ? $0 : nil }.flatMap { list in shown.row.flatMap { presenter.views[$0] }.flatMap { row(of: $0, in: list) } })
        lastPrimaryTarget = primaryTarget?.id
        lastDetail = shown.detail?.id
    }

    /// Show `own` in the pane, laid out at its size, or with nil give the
    /// one shown back to its route, where it is `display: none` again.
    private func showPlaceholder(_ own: NodeView?, in pane: BlockView? = nil) {
        if let shown = placeholder, shown !== own || !presenter.blocks.owns(shown) {
            placeholder = nil
            presenter.blocks.release(shown)
            presenter.keyViewLoopStale = true
        }
        guard let own, let pane else { return }
        if placeholder === own {
            // Cleared first: the answer can be applied before this returns.
            if placeholderRestyled { placeholderRestyled = false; presenter.blocks.showAgain(own) }
            return
        }
        placeholder = own
        placeholderRestyled = false
        presenter.blocks.show(own, in: pane, block: .size(pane.bounds.size), placement: placement(of: own, in: pane), placeholder: true)
        presenter.keyViewLoopStale = true
    }

    /// Painted lists in split columns draw their rows' chevrons no
    /// more than a table does (TableInkMac.swift `rowDisclosure`); ones that
    /// leave the column draw them again. A table's rows are its feed's.
    private func veil(_ lists: [NodeView]) {
        let changed = veiled.count != lists.count || zip(veiled, lists).contains { $0 !== $1 }
        if changed {
            for old in veiled where !lists.contains(where: { $0 === old }) { old.rowDisclosure(hidden: false) }
            veiled = lists
            rowsChanged = true
        }
        if rowsChanged { for list in lists { list.rowDisclosure(hidden: true) } }
        rowsChanged = false
    }

    /// The row of `list` that holds `node`: the list's child, or a
    /// section's in it; in the grouped form (`listStyle`, whose children
    /// are sections) a child of a section's card.
    private func row(of node: NodeView, in list: NodeView) -> NodeView? {
        func above(_ view: NSView?) -> NodeView? {
            view.flatMap { sequence(first: $0, next: \.superview).dropFirst().first { $0 is NodeView } as? NodeView }
        }
        func section(_ view: NodeView?) -> Bool {
            guard view?.props["semanticTag"] == "section", let parent = above(view) else { return false }
            return parent === list || parent.props["listItemKey"] != nil && above(parent) === list
        }
        let grouped = list.props["listStyle"] != nil
        var view: NodeView? = node
        while let row = view, row !== list {
            let parent = above(row)
            let sectionPart = grouped ? parent : row
            if section(above(sectionPart)), ["header", "footer"].contains(sectionPart?.props["semanticTag"] ?? "") { return nil }
            if grouped ? section(above(parent)) : parent === list || section(parent) { return row }
            view = parent
        }
        return nil
    }

    /// Whether the platform draws `list`'s selected row: its rows are a
    /// list's (the grouped form, or rows Contract marks), not the author's
    /// own (`appearance="none"`, or an arrangement Contract leaves), as
    /// `TableHost` reads them.
    private static func marksRows(_ list: NodeView) -> Bool {
        list.style["appearance"]?.string != "none" && (list.props["listStyle"] != nil || list.props["listRows"] == "true")
    }

    /// The split's painted list, where `node` is what a click on one of its
    /// rows presses (`rowPress`): a route that comes with its press is that
    /// row's detail, as one that comes with a table's row press is
    /// (`TableFeed.pressRow`).
    func paintedRowList(_ node: NodeView) -> UInt32? {
        guard active else { return nil }
        for list in veiled {
            guard let row = row(of: node, in: list) else { continue }
            if (presenter.tables.authoredRow(of: row) ?? row).rowPress === node { return list.id }
        }
        return nil
    }

    /// Draw `row` selected, and no other row of a painted list (D5). Asked
    /// again after every batch, and as its window's key state or first
    /// responder changes.
    private func mark(_ row: NodeView?) {
        // A row that was destroyed is no longer `marked`, but its selection is still in its holder.
        if marked !== row || row == nil {
            // Changed first: the old row's ink is read again as unemphasized.
            let old = marked, was = markEmphasized
            marked = row
            markEmphasized = false
            markLayer.removeFromSuperlayer()
            if was { old?.rowEmphasisChanged(false) }
        }
        // A table draws no separator beside its selected row, above it or under it.
        var beside: [NodeView] = []
        if let row {
            let siblings = NodeView.committed(row.superview?.subviews ?? []).filter { presenter.views[$0.id] === $0 && ($0 === row || !$0.isHidden) }
            beside = [row]
            if let index = siblings.firstIndex(where: { $0 === row }), index > 0 { beside.append(siblings[index - 1]) }
        }
        for node in unseparated.allObjects where !beside.contains(where: { $0 === node }) {
            node.hideGroupedSeparator(false); presenter.tables.hideLine(of: node, false)
        }
        unseparated.removeAllObjects()
        for node in beside { node.hideGroupedSeparator(true); presenter.tables.hideLine(of: node, true); unseparated.add(node) }
        if markWindow?.window !== row?.window {
            markWindow = row?.window.map { MarkWindow($0) { [weak self] in self?.restyleMark() } }
        }
        restyleMark()
    }

    private func restyleMark() {
        guard let row = marked else { return }
        let emphasized = listHasKeys(row)
        if emphasized != markEmphasized {
            markEmphasized = emphasized
            row.rowEmphasisChanged(emphasized)
        }
        row.drawSelection(markLayer, emphasized: emphasized)
    }

    /// `view`'s appearance or the system's colours changed: the selection
    /// drawn behind it is coloured again.
    func recolor(_ view: NodeView) {
        if view === marked { view.colorSelection(markLayer) }
    }

    /// Whether a table in the list's place would be first responder in a
    /// key window: the keyboard is in the list, or at what holds it (the
    /// window, the page), not in the detail, the toolbar or a field, one in
    /// the list's rows too.
    private func listHasKeys(_ row: NodeView) -> Bool {
        guard let window = row.window, window.isKeyWindow, let list = veiled.first(where: { row.isDescendant(of: $0) }) else { return false }
        guard let responder = window.firstResponder as? NSView else { return true }
        if responder is NSText || responder is NSControl { return false }
        return responder.isDescendant(of: list) || list.isDescendant(of: responder)
    }

    private func release(where gone: (UInt32) -> Bool) {
        for (id, entry) in held where gone(entry.list) && !presenter.isLeaving(entry.route) {
            held[id] = nil
            presenter.blocks.release(entry.route)
            entry.route.sheetGroundChanged()
            presenter.keyViewLoopStale = true
        }
    }

    func placement(of route: NodeView, in pane: NSView) -> BlockPlacement? {
        var parent = presenter.blocks.parent(of: route)
        while let view = parent {
            if let node = view as? NodeView, node.window != nil, node.window === pane.window {
                return BlockPlacement(rect: node.convertNativePresentation(pane.bounds, from: pane), within: node.id)
            }
            parent = view.superview
        }
        return nil
    }

    private var samplingPlacement = false
    /// Runtime reads sample native movement even when the pane's model frame is unchanged.
    func samplePlacement() {
        // Re-entry: a read that a resize told here raises finds this pass sampling the same panes; nothing is dropped.
        guard !samplingPlacement else { return }
        samplingPlacement = true
        defer { samplingPlacement = false }
        if active, held.values.contains(where: { $0.pane == .middle }), let pane = controller?.middlePane { resizedMiddle(pane.bounds.size) }
        if active, held.values.contains(where: { $0.pane == .detail }) || placeholder != nil, let pane = controller?.detailPane { resized(pane.bounds.size) }
        cover.resize()
    }

    private func resizedMiddle(_ size: CGSize) {
        let routes = held.values.filter { $0.pane == .middle }.map(\.route)
        for route in routes { presenter.blocks.resize(route, .size(size), placement: controller.map { placement(of: route, in: $0.middlePane) } ?? nil) }
    }

    private func resized(_ size: CGSize) {
        let shown = held.values.filter { $0.pane == .detail }.map(\.route) + [placeholder].compactMap { $0 }.filter(presenter.blocks.owns)
        for route in shown { presenter.blocks.resize(route, .size(size), placement: controller.map { placement(of: route, in: $0.detailPane) } ?? nil) }
    }

    /// Show each split list's owning or current row; no target or no such row clears it. The owning row the table was
    /// told of stays selected once its view shows another item: the table holds the selected item by its key
    /// (`TableFeed.sync`), as an AppKit table keeps its selection through a scroll.
    private func select(_ shown: Shown) {
        let primaryTarget = shown.middle ?? shown.detail
        selectTable(shown.table, target: primaryTarget?.id, lastTarget: lastPrimaryTarget, row: shown.row, item: shown.item, owner: shown.owner, told: &selected)
        selectTable(shown.middleTable, target: shown.detail?.id, lastTarget: lastDetail, row: shown.middleRow, item: shown.middleItem, owner: shown.middleOwner, told: &selectedMiddle)
    }
    private func selectTable(_ table: UInt32?, target: UInt32?, lastTarget: UInt32?, row: UInt32?, item: SplitItem?, owner: UInt32?, told: inout Told?) {
        guard let table, let feed = presenter.tables.feeds[table] else { return }
        if target == nil {
            if lastTarget != nil { feed.show(selected: nil) }
            told = nil
        } else if let item {
            if told != .item(table: table, detail: target, item, of: owner) {
                if feed.show(selectedItem: item) { told = .item(table: table, detail: target, item, of: owner) }
            }
        } else if row == nil {
            if let owner, told == .rebound(table: table, of: owner) { return }
            if told != nil { feed.show(selected: nil) }
            told = nil
        } else if let row, told != .row(table: table, detail: target, row, of: owner) {
            // Told once for a target and its row, and again until the row is mounted: not on every batch of a scroll.
            if feed.show(selected: row) { told = .row(table: table, detail: target, row, of: owner) }
        }
    }
    /// What a table was last told of: a target and its item key or row view,
    /// or a rebound row view without an item key.
    private enum Told: Equatable {
        case row(table: UInt32, detail: UInt32?, UInt32, of: UInt32?)
        case item(table: UInt32, detail: UInt32?, SplitItem, of: UInt32?)
        case rebound(table: UInt32, of: UInt32)
    }
    private var selected: Told?
    private var selectedMiddle: Told?

    /// The person took the selection off a split list's row (a Command-click on
    /// it): the pane beside it shows nothing, so its routes go, as the stack goes back.
    func deselected(_ list: UInt32) {
        guard active else { return }
        if shown?.middleTable == list {
            closeDetail()
        } else if shown?.table == list {
            if closeDetail() { closeMiddle() }
        }
    }

    /// Leave the detail pane's routes, top first, each the way its stack goes
    /// back (`NavigationHost.dismiss`). True when the pane shows none after.
    @discardableResult func closeDetail() -> Bool {
        for _ in 0..<32 {
            guard active, let top = shown?.detail else { return true }
            if presenter.navigationHost.dismiss(top) != nil || shown?.detail === top { return false }
        }
        return shown?.detail == nil
    }

    /// Leave the middle column's route, as its stack goes back (`NavigationHost.dismiss`).
    /// True when no middle route remains.
    @discardableResult func closeMiddle() -> Bool {
        guard active, let middle = shown?.middle else { return true }
        return presenter.navigationHost.dismiss(middle) == nil && shown?.middle !== middle
    }

    /// The page's ground changed colour.
    func groundChanged() {
        controller?.middle.groundChanged()
        controller?.detail.groundChanged()
    }

    // MARK: The agent

    /// `state.window.split` (the agent).
    var summary: [String: Any] {
        guard let controller, active, let shown else { return ["installed": false, "wanted": wanted] }
        return ["installed": true, "triple": shown.triple, "list": Int(shown.list.id), "table": shown.table.map { Int($0) } ?? NSNull(),
                "listWidth": InspectionValue.r2(controller.listColumnWidth),
                "middle": shown.middle.map { Int($0.id) } ?? NSNull(),
                "middleTable": shown.middleTable.map { Int($0) } ?? NSNull(),
                "middleWidth": InspectionValue.r2(controller.middleWidth),
                "authoredMiddleWidth": shown.middleWidth.map { InspectionValue.r2($0) } ?? NSNull(),
                "middleRow": shown.middleRow.map { Int($0) } ?? NSNull(),
                "detailWidth": InspectionValue.r2(controller.detailWidth),
                "authoredWidth": shown.width.map { InspectionValue.r2($0) } ?? NSNull(),
                "routes": shown.routes.map { Int($0.id) }, "detail": shown.detail.map { Int($0.id) } ?? NSNull(),
                "base": shown.base, "row": shown.row.map { Int($0) } ?? NSNull(), "empty": controller.detail.saysNothing ?? NSNull(),
                "placeholder": placeholder.map { Int($0.id) } ?? NSNull(), "marked": marked.map { Int($0.id) } ?? NSNull()]
    }
}

/// What a painted list's selected row hears of its window: whether it is
/// key, and its first responder, either of which moves the emphasis. It
/// stops observing the first responder as the window closes, before an
/// owner can release the window ahead of the session.
private final class MarkWindow {
    weak var window: NSWindow?
    private var tokens: [NSObjectProtocol] = []
    private var responder: NSKeyValueObservation?
    init(_ window: NSWindow, changed: @escaping () -> Void) {
        self.window = window
        let center = NotificationCenter.default
        tokens = [NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification].map {
            center.addObserver(forName: $0, object: window, queue: .main) { _ in changed() }
        }
        tokens.append(center.addObserver(forName: NSWindow.willCloseNotification, object: window, queue: .main) { [weak self] _ in
            self?.responder?.invalidate()
        })
        responder = window.observe(\.firstResponder) { _, _ in changed() }
    }
    deinit {
        responder?.invalidate()
        tokens.forEach(NotificationCenter.default.removeObserver)
    }
}
#endif
