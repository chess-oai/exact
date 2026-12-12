#if os(iOS)
import UIKit

final class ArrangementPaneController: UIViewController {
    let node: NodeView
    let room: () -> CGSize
    let changed: () -> Void
    package init(node: NodeView, room: @escaping () -> CGSize, changed: @escaping () -> Void) {
        self.node = node; self.room = room; self.changed = changed
        super.init(nibName: nil, bundle: nil)
    }
    package required init?(coder: NSCoder) { nil }
    override func loadView() {
        view = MeasuredPaneView(node: node, room: room)
        view.clipsToBounds = true
    }
    @discardableResult
    func contentChanged() -> Bool {
        guard let pane = viewIfLoaded as? MeasuredPaneView, pane.refresh() else { return false }
        pane.invalidateIntrinsicContentSize()
        parent?.view.setNeedsLayout()
        return true
    }
    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        _ = contentChanged()
    }
    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        // Tell the pane's block and update in this layout, as a route's block is, so that its content moves in the animation
        // UIKit lays it out in
        Presenter.inPaneLayout { [presenter = node.presenter] in
            presenter?.owners.publish()
        }
        changed()
    }
    override func viewSafeAreaInsetsDidChange() {
        super.viewSafeAreaInsetsDidChange()
        SafeAreaSteps.react(self) { [weak self] in
            guard let self else { return }
            view.setNeedsLayout()
            changed()
        }
    }
    /// UIKit hides a pane by taking its controller out of the arrangement and shows it by putting it back, either of which
    /// can leave its sibling's layout, and so the calls above, untouched
    override func didMove(toParent parent: UIViewController?) {
        super.didMove(toParent: parent)
        node.presenter?.menus.kept.syncOwed = true
        changed()
    }
}

/// A UIKit container measures its Contract subtree at the width and priorities UIKit offers.
package final class MeasuredPaneView: UIView {
    package let node: NodeView
    package var layoutChanged: (() -> Void)?
    private let room: () -> CGSize
    private struct Measurement {
        let block: HostBlock
        let stamp: UInt64
        let size: CGSize?
    }
    private var intrinsic: Measurement?
    private var fitting: Measurement?
    private var proposal: (size: CGSize, horizontal: UILayoutPriority, vertical: UILayoutPriority)?
    private var measuring = false

    package init(node: NodeView, room: @escaping () -> CGSize) {
        self.node = node; self.room = room
        super.init(frame: .zero)
    }
    package required init?(coder: NSCoder) { nil }

    package override func layoutSubviews() {
        super.layoutSubviews()
        layoutChanged?()
    }

    package override func didMoveToSuperview() {
        super.didMoveToSuperview()
        node.presenter?.menus.kept.syncOwed = true
    }

    package override func didMoveToWindow() {
        super.didMoveToWindow()
        node.presenter?.menus.kept.syncOwed = true
        layoutChanged?()
    }

    package override var intrinsicContentSize: CGSize {
        intrinsic = measure(intrinsicBlock, previous: intrinsic)
        return intrinsic?.size ?? CGSize(width: UIView.noIntrinsicMetric, height: UIView.noIntrinsicMetric)
    }

    /// The block the pane's intrinsic size is measured in: the enclosing element's room, which is independent of the
    /// pane's allocation, with the pane's own percentages on the axis its split sizes cyclic, since the allocation this
    /// answer decides is their basis (LLP 1123 D7). Across, they keep the room.
    private var intrinsicBlock: HostBlock {
        let room = room(), sized = splitAxis
        return HostBlock(width: sized == .horizontal ? .content(room.width) : .region(room.width),
                         height: sized == .vertical ? .content(room.height) : .region(room.height))
    }

    /// A fitting query's block: a required axis is the target's length; the axis the pane's split sizes fits the
    /// content with the pane's own percentages there cyclic, as `intrinsicBlock`; another fits it within the target.
    private func fittingBlock(_ size: CGSize, horizontal: UILayoutPriority, vertical: UILayoutPriority) -> HostBlock {
        let sized = splitAxis
        let axis = { (length: CGFloat, priority: UILayoutPriority, along: Bool) -> HostBlock.Axis in
            let finite = max(0, min(length, CGFloat(Float.greatestFiniteMagnitude)))
            return priority == .required ? .size(finite) : along ? .content(finite) : .region(finite)
        }
        return HostBlock(width: axis(size.width, horizontal, sized == .horizontal), height: axis(size.height, vertical, sized == .vertical))
    }

    /// The axis the pane's split arrangement sizes it along (`UIArrangementViewController.ViewState.splitAxis`), none
    /// outside a split.
    private var splitAxis: UIAxis? {
        guard #available(iOS 27.1, *), let holder = next as? UIViewController, let arrangement = holder.parent as? UIArrangementViewController,
              let placement = arrangement.placement(for: holder) else { return nil }
        return arrangement.state(for: placement)?.splitAxis
    }

    package override func sizeThatFits(_ size: CGSize) -> CGSize {
        fit(size, horizontal: .fittingSizeLevel, vertical: .fittingSizeLevel) ?? .zero
    }

    package override func systemLayoutSizeFitting(_ targetSize: CGSize) -> CGSize {
        systemLayoutSizeFitting(targetSize, withHorizontalFittingPriority: .fittingSizeLevel, verticalFittingPriority: .fittingSizeLevel)
    }

    package override func systemLayoutSizeFitting(_ targetSize: CGSize, withHorizontalFittingPriority horizontal: UILayoutPriority,
                                         verticalFittingPriority vertical: UILayoutPriority) -> CGSize {
        fit(targetSize, horizontal: horizontal, vertical: vertical)
            ?? super.systemLayoutSizeFitting(targetSize, withHorizontalFittingPriority: horizontal, verticalFittingPriority: vertical)
    }

    private func fit(_ size: CGSize, horizontal: UILayoutPriority, vertical: UILayoutPriority) -> CGSize? {
        proposal = (size, horizontal, vertical)
        fitting = measure(fittingBlock(size, horizontal: horizontal, vertical: vertical), previous: fitting)
        return fitting?.size
    }

    private func measure(_ block: HostBlock, previous: Measurement?) -> Measurement {
        let held = previous?.block == block ? previous?.size : nil
        guard !measuring, let presenter = node.presenter, presenter.views[node.id] === node,
              let session = presenter.session, !Owner.shared.isServingMain else {
            return Measurement(block: block, stamp: 0, size: held)
        }
        let stamp = session.runtime.layoutStamp()
        if stamp != 0, let previous, previous.block == block, previous.stamp == stamp { return previous }
        measuring = true
        defer { measuring = false }
        guard let measured = session.runtime.measureBlock(node.id, in: block) else {
            // An initial allocation or pending layout may not be measurable yet. Retry after its batch.
            return Measurement(block: block, stamp: 0, size: held)
        }
        return Measurement(block: block, stamp: stamp, size: measured.used)
    }

    package func refresh() -> Bool {
        let before = (intrinsic?.size, fitting?.size)
        if intrinsic != nil { intrinsic = measure(intrinsicBlock, previous: intrinsic) }
        if let last = fitting, let proposal { fitting = measure(fittingBlock(proposal.size, horizontal: proposal.horizontal, vertical: proposal.vertical), previous: last) }
        // Allocation reports advance the layout stamp too; only a different answer invalidates UIKit.
        return before.0 != intrinsic?.size || before.1 != fitting?.size
    }
}

/// UIKit containment for two retained authored panes
@available(iOS 27.1, *)
package final class ArrangementHost {
    private unowned let presenter: Presenter
    /// The boxes a hatch arranges, each with the controller it gave.
    private var requests: [UInt32: UIArrangementViewController] = [:]
    /// The other boxes whose author says `arrangement` (LLP 1188 D3): the controller Exact made for each, and the word it has.
    private var authored: [UInt32: (controller: UIArrangementViewController, word: String)] = [:]
    /// The boxes whose author's arrangement cannot stand, and why, as the journal was last told.
    private var refusals: [UInt32: String] = [:]
    private var syncingInsets = false
    /// A sync asked for while one runs, by a UIKit callback inside its writes: the running one queues a pass as it ends.
    private var syncOwed = false
    private var layoutPending = false
    /// The panes UIKit hid at the last pass, after its layout, which the covers read: a report can find UIKit's views
    /// partway through a change
    package private(set) var hidden: Set<UInt32> = []
    /// Panes observed hidden synchronously in `layoutChanged()`, independent of the deferred-published `hidden` cover set.
    private var liveHidden: Set<UInt32> = []
    /// Those the kernel is told are covered whole
    package var covered: Set<UInt32> { hidden.filter { presenter.views[$0] != nil && !presenter.menus.ownsCover($0) } }
    private var children: [UInt32: [UInt32]] = [:]
    private(set) var entries: [UInt32: Entry] = [:]
    /// Pane nodes currently held by an arrangement, for O(1) visibility checks from `NodeView.hasLayoutBox`.
    private var paneHolders: [UInt32: (entry: Entry, holder: ArrangementPaneController)] = [:]

    final class Entry {
        let node: NodeView
        let controller: UIArrangementViewController
        let panes: [NodeView]
        let holders: [ArrangementPaneController]
        package init(node: NodeView, controller: UIArrangementViewController, panes: [NodeView], changed: @escaping () -> Void) {
            self.node = node; self.controller = controller; self.panes = panes
            holders = panes.map { ArrangementPaneController(node: $0, room: { [weak node] in node?.container.bounds.size ?? .zero }, changed: changed) }
            for holder in holders { holder.loadViewIfNeeded() }
            controller.setViewController(holders[0], for: .primary)
            controller.setViewController(holders[1], for: .secondary)
        }
        func isHidden(_ holder: ArrangementPaneController) -> Bool {
            // Read view visibility because an overlay's `state(for:)` reports both panes hidden while both stay on screen
            var current: UIView? = holder.view
            while let view = current {
                if view.isHidden { return true }
                if view === controller.view { return false }
                current = view.superview
            }
            return true
        }
    }

    package init(_ presenter: Presenter) { self.presenter = presenter }

    func set(_ node: UInt32, controller: UIArrangementViewController?) -> Bool {
        guard let root = presenter.views[node] else { return false }
        if controller != nil, paneIDs(of: root) == nil { return false }
        if let controller, entries[node]?.controller !== controller {
            guard controller.parent == nil, controller.viewIfLoaded?.superview == nil,
                  controller.viewController(for: .primary) == nil,
                  controller.viewController(for: .secondary) == nil else { return false }
        }
        if let controller, requests.contains(where: { $0.key != node && $0.value === controller }) { return false }
        requests[node] = controller
        sync()
        return true
    }

    /// The arrangement an author's word names, for `give` to set on a controller; `nil` for a word that names none.
    private static func named(_ word: String) -> ((UIArrangementViewController, Bool) -> Void)? {
        switch word {
        case "split": return { $0.updateArrangement(.split, animated: $1) }
        case "split horizontal": return { $0.updateArrangement(.split.axes(.horizontal), animated: $1) }
        case "split vertical": return { $0.updateArrangement(.split.axes(.vertical), animated: $1) }
        case "overlay": return { $0.updateArrangement(.overlay, animated: $1) }
        case "overlay horizontal": return { $0.updateArrangement(.overlay.axes(.horizontal), animated: $1) }
        case "overlay vertical": return { $0.updateArrangement(.overlay.axes(.vertical), animated: $1) }
        default: return nil
        }
    }

    /// Take up what the authors say now, an outer box before one inside it. A box a hatch arranges is the hatch's.
    private func readAuthored() {
        let carriers = presenter.carrying("arrangement").filter { $0.props["arrangement"] != "none" && requests[$0.id] == nil }
        guard !authored.isEmpty || !refusals.isEmpty || !carriers.isEmpty else { return }
        var said: [UInt32: String] = [:], refused: [UInt32: String] = [:], boxes: [UInt32: UInt32] = [:]
        for entry in entries.values { for holder in entry.holders where holder.node.superview === holder.view { boxes[holder.node.id] = entry.node.id } }
        // Up to a dialog or a popover. UIKit takes the view of a pane it hides out, and a stack's containers hold its routes'.
        let parent = { [presenter, boxes] (id: UInt32) -> UInt32? in presenter.menus.ownsCover(id) ? nil : boxes[id] ?? presenter.logicalParent(of: id) }
        let around = Set(presenter.navigation.routeSurfaces.values.flatMap { sequence(first: $0.node.id, next: parent).dropFirst() })
        let placed = carriers.map { ($0, Array(sequence(first: $0.id, next: parent).dropFirst())) }
        for (node, above) in placed.sorted(by: { $0.1.count < $1.1.count }) {
            let word = node.props["arrangement"] ?? ""
            let why: String? = if Self.named(word) == nil { "\"\(word)\" is no arrangement" } else if around.contains(node.id) { "it holds a stack's routes" } else { misplaced(node, above, inside: said) }
            if let why { refused[node.id] = why } else { said[node.id] = word }
        }
        for (id, why) in refused where refusals[id] != why {
            presenter.session?.log("`arrangement` on \(presenter.views[id]?.props["testId"] ?? "#\(id)") is laid out in CSS: \(why)")
        }
        refusals = refused
        authored = authored.filter { said[$0.key] != nil }
        for (id, word) in said {
            guard let held = authored[id] else { authored[id] = (UIArrangementViewController(), word); continue }
            authored[id]?.word = word
            // Outside the batch, as a hatch's `changed` runs: UIKit lays the panes out in the animation
            if held.word != word { presenter.session?.afterApplying { [weak self] in self?.give(id, to: held.controller, animated: true) } }
        }
    }

    /// Why UIKit's arrangement cannot stand at `node`, for an author who asks for one (LLP 1188 D3), with the arrangements
    /// already admitted: Apple advises against one in a scroll view, a split view or another container that could put part
    /// of it out of reach, and for navigation around one.
    private func misplaced(_ node: NodeView, _ above: [UInt32], inside admitted: [UInt32: String]) -> String? {
        let ids = childIDs(of: node)
        if ids.count != 2 { return "it has not two children" }
        if ids.contains(where: presenter.menus.ownsCover) { return "a child is a dialog or a popover" }
        if ([node.id] + above).contains(where: { presenter.views[$0].map { $0.scrollView != nil || $0.scrollDormant } ?? false }) { return "it is in a scroll view" }
        if above.contains(where: { admitted[$0] != nil || requests[$0] != nil }) { return "it is in another arrangement" }
        return ViewPresentation.controller(for: node, layout: true)?.splitViewController == nil ? nil : "it is in a split view's column"
    }

    /// Give box `id`'s controller the word its author says now, while it is the author's.
    private func give(_ id: UInt32, to controller: UIArrangementViewController, animated: Bool) {
        guard let held = authored[id], held.controller === controller else { return }
        // Off screen there is nothing to animate
        Self.named(held.word)?(controller, animated && controller.viewIfLoaded?.window != nil)
    }

    func record(_ node: NodeView, children ids: [UInt32]) {
        let arranged = node.props["hatch"] != nil || node.props["arrangement"] != nil || requests[node.id] != nil || entries[node.id] != nil
        children[node.id] = arranged ? ids : nil
    }

    package func owns(_ node: NodeView, under parent: NodeView) -> Bool {
        entries[parent.id]?.panes.contains { $0 === node } == true
    }

    /// Lays the arrangement of the box `node` over the box's bounds, which reach outsets and shifts, in the
    /// coordinates of the view that holds the arrangement's (`NodeView.fitArrangement`). A box that scrolls keeps its
    /// arrangement in its content: its reach is its scroll view's.
    func fitReachedBox(_ node: NodeView) {
        guard node.scrollView == nil, let entry = entries[node.id], entry.node === node, let holder = entry.controller.view.superview else { return }
        entry.controller.view.frame = node.convert(node.ownBox, to: holder)
    }

    func sync() {
        readAuthored()
        let wanted = authored.mapValues(\.controller).merging(requests) { _, given in given }
        guard !wanted.isEmpty || !entries.isEmpty else { return }
        var structureChanged = false
        for (id, entry) in entries where wanted[id] !== entry.controller || presenter.views[id] !== entry.node || entry.panes.contains(where: { presenter.views[$0.id] !== $0 }) || (children[id] != nil && children[id] != entry.panes.map(\.id)) {
            structureChanged = true
            retire(entry); entries[id] = nil
            if presenter.views[id] === entry.node {
                if entry.node.scrollView == nil { presenter.owners.applyBoxReach(id) }
                presenter.placeChildren(entry.node, children[id] ?? entry.panes.map(\.id))
            }
            // Its panes are no longer hidden by UIKit: their covers go with the next layout pass.
            layoutChanged()
        }
        for (id, controller) in wanted where entries[id] == nil {
            guard let node = presenter.views[id], let owner = ViewPresentation.controllers(for: node, layout: true).first,
                  let ids = paneIDs(of: node) else { continue }
            structureChanged = true
            let panes = ids.compactMap { presenter.views[$0] }
            let entry = Entry(node: node, controller: controller, panes: panes) { [weak self] in self?.layoutChanged() }
            entries[id] = entry
            for holder in entry.holders { paneHolders[holder.node.id] = (entry, holder) }
            give(id, to: controller, animated: false)
            owner.addChild(controller)
            controller.view.frame = node.scrollView == nil ? node.ownBox : node.container.bounds
            controller.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            node.container.addSubview(controller.view)
            if node.reach != .zero { fitReachedBox(node) }
            controller.didMove(toParent: owner)
            controller.view.layoutIfNeeded()
            // Keep visible content in its window while changing containment
            for holder in entry.holders {
                holder.view.addSubview(holder.node)
                writeScrollers(in: holder.node)
            }
            if node.scrollView == nil { presenter.owners.applyBoxReach(id) }
        }
        let insetsChanged = syncInsets()
        let sizesChanged = refreshContentSizes()
        if structureChanged || insetsChanged || sizesChanged {
            presenter.owners.publish()
        }
    }

    @discardableResult
    private func refreshContentSizes() -> Bool {
        let hosted = presenter.viewport.window != nil
        var changed = false
        for entry in entries.values {
            if hosted && entry.controller.view.window == nil { continue }
            for holder in entry.holders {
                let respected = holder.viewRespectsSystemMinimumLayoutMargins
                holder.followMinimumMargins(of: holder.node)
                if holder.viewRespectsSystemMinimumLayoutMargins != respected { changed = true }
                if holder.contentChanged() { changed = true }
            }
        }
        return changed
    }

    /// The box's authored children, which an arrangement's panes are while UIKit holds them.
    private func childIDs(of node: NodeView) -> [UInt32] {
        children[node.id] ?? entries[node.id]?.panes.map(\.id) ?? presenter.flats.children(of: node.id) ?? node.structuralChildren.map(\.id)
    }

    /// Promote flat leaves so both authored children can enter UIKit containment
    private func paneIDs(of node: NodeView) -> [UInt32]? {
        let ids = childIDs(of: node)
        guard ids.count == 2 else { return nil }
        for id in ids where presenter.views[id] == nil { presenter.flats.promote(id) }
        return ids.allSatisfy { presenter.views[$0] != nil } ? ids : nil
    }

    package func route(of node: NodeView) -> (any RouteSurface)? {
        ViewPresentation.controllers(for: node, layout: true).compactMap { $0 as? any RouteSurface }.first
    }

    /// Writes each scroller in `pane` from the terms it keeps, in the owner view the pane has moved to: D14's writer
    /// measured it in the one the pane left, and unchanged terms bring no other write (LLP 1123 D14).
    private func writeScrollers(in pane: NodeView) {
        for view in presenter.views.values where view.isDescendant(of: pane) { view.writeKeptTerms() }
    }

    private func retire(_ entry: Entry) {
        // Before the panes move, whose callbacks a pass may be running under
        for holder in entry.holders where paneHolders[holder.node.id]?.holder === holder { paneHolders[holder.node.id] = nil }
        let ids = children[entry.node.id] ?? entry.panes.map(\.id)
        let held = entry.holders.filter { $0.node.superview === $0.view }.map(\.node)
        for pane in held where presenter.views[pane.id] !== pane || !ids.contains(pane.id) { pane.removeFromSuperview() }
        for id in ids {
            if let pane = held.first(where: { $0.id == id }), presenter.views[id] === pane {
                entry.node.container.addSubview(pane)
                writeScrollers(in: pane)
            }
        }
        entry.controller.willMove(toParent: nil)
        entry.controller.view.removeFromSuperview()
        entry.controller.removeFromParent()
        entry.controller.setViewController(nil, for: .primary)
        entry.controller.setViewController(nil, for: .secondary)
    }

    /// Follow authored pane order across the UIKit containment boundary.
    func panes(in node: NodeView) -> [NodeView]? {
        guard let entry = entries[node.id] else { return nil }
        return entry.holders.filter { !entry.isHidden($0) && presenter.views[$0.node.id] === $0.node }.map(\.node)
    }

    /// Authored panes held by UIKit for `node`, preserving box text when its children sit in pane controllers.
    /// The authored panes currently held in this arrangement box's pane controllers, in pane order.
    func authoredPanes(in node: NodeView) -> [NodeView]? {
        guard let entry = entries[node.id] else { return nil }
        return entry.holders.compactMap {
            $0.node.superview === $0.view && presenter.views[$0.node.id] === $0.node ? $0.node : nil
        }
    }

    /// A pane's scroll inset changed; notify layout when arrangements are active.
    func scrollInsetMoved(_ id: UInt32) { if paneHolders[id] != nil { layoutChanged() } }

    private func syncLiveHidden() {
        let nowHidden = Set(hiddenPanes)
        let newlyHidden = nowHidden.subtracting(liveHidden)
        let newlyShown = liveHidden.subtracting(nowHidden)
        guard !newlyHidden.isEmpty || !newlyShown.isEmpty else { return }
        NodeView.scrollLayoutEpoch &+= 1
        presenter.menus.kept.syncOwed = true
        liveHidden = nowHidden
        for id in newlyHidden { presenter.views[id].map(keepPlace) }
        guard let rasters = presenter.session?.rasters else { return }
        for id in newlyHidden {
            if let pane = presenter.views[id] { rasters.destinationsChanged(under: pane) }
        }
        if !newlyShown.isEmpty { rasters.destinationsChanged() }
    }

    /// Saves the place of a pane UIKit has just hidden, as CSS `scrollLeft` and `scrollTop`, while its scroll view
    /// still holds it, for `NodeView.applyPendingScroll` to restore when the pane has a port again. The batch that
    /// takes the pane's box saves only what was captured before it, and a list's scroller is not captured
    /// (`captureScrollPosition`), so a virtualized list would come back at its top.
    private func keepPlace(of pane: NodeView) {
        guard pane.hiddenScroll == nil, let scroll = pane.scrollView, !scroll.bounds.isEmpty else { return }
        // A position carried from another scroll view gives way to a scroll under way, as `applyPendingScroll` has it
        let carried = pane.extras?.pendingScrollTransfer == true && pane.scrollUnderWay(scroll) ? nil : pane.pendingScrollTop
        let top = carried.map { CGFloat($0) } ?? (scroll.contentOffset.y + pane.scrollTopInset(scroll))
        pane.hiddenScroll = CGPoint(x: scroll.contentOffset.x + pane.scrollLeftInset(scroll), y: top)
    }

    private func layoutChanged() {
        NodeView.scrollLayoutEpoch &+= 1
        // Drop live raster handoffs synchronously whenever a pane becomes hidden,
        // independently of deferred inset and cover work (LLP 1145 D5).
        syncLiveHidden()
        guard !layoutPending else { return }
        layoutPending = true
        // Read UIKit's safe area after its current layout has finished
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            layoutPending = false
            // Reconcile live visibility for any change that occurred without a
            // synchronous callback before this deferred pass ran (LLP 1145 D5).
            syncLiveHidden()
            // With nothing arranged too: the panes of a retired arrangement give their covers and their own insets up
            let shown = hidden
            hidden = Set(hiddenPanes)
            // A pane hidden or shown hides its pictures without laying them out (LLP 1145 D5)
            if hidden != shown { presenter.session?.rasters?.destinationsChanged() }
            let arranging = !entries.isEmpty
            if arranging {
                syncInsets()
                refreshContentSizes()
                presenter.owners.publish()
            }
            presenter.navigation.coversChanged()
        }
    }

    @discardableResult
    private func syncInsets() -> Bool {
        guard !syncingInsets else { syncOwed = true; return false }
        syncingInsets = true
        defer {
            syncingInsets = false
            if syncOwed { syncOwed = false; layoutChanged() }
        }
        var changed = adoptOwners()
        // Each pane is an owner: its edges follow the scrollers the kernel registers on them
        // (LLP 1123, the insets model's rule 4), UIKit hands it its band where its box reaches (D13),
        // and the writer holds its scrollers' insets and policy.
        for entry in entries.values {
            for holder in entry.holders {
                let edges = presenter.owners.edgeScrollers[holder.node.id]
                for (edge, id) in [(NSDirectionalRectEdge.top, edges?.top), (.bottom, edges?.bottom)] {
                    let scroll = id.flatMap { presenter.views[$0]?.scrollView }
                    if holder.contentScrollView(for: edge) !== scroll {
                        holder.setContentScrollView(scroll, for: edge)
                        changed = true
                    }
                }
            }
        }
        if changed { NodeView.scrollLayoutEpoch &+= 1 }
        return changed
    }

    /// Move each arrangement under the controller that holds its node now. A route adopts its
    /// content after the arrangement is made, and UIKit gives a child controller's view the safe
    /// area of its parent's, so an arrangement left under the root misses the route's bars.
    @discardableResult
    private func adoptOwners() -> Bool {
        var moved = false
        for entry in entries.values {
            guard let owner = ViewPresentation.controllers(for: entry.node, layout: true).first, entry.controller.parent !== owner else { continue }
            entry.controller.willMove(toParent: nil)
            entry.controller.removeFromParent()
            owner.addChild(entry.controller)
            entry.controller.didMove(toParent: owner)
            moved = true
        }
        return moved
    }

    /// Native-hidden panes take no room in the authored edge chain.
    package var hiddenPanes: [UInt32] {
        entries.values.flatMap { entry in
            entry.holders.filter { entry.isHidden($0) }.map { $0.node.id }
        }
    }

    /// Whether `node` is a pane whose native container currently hides it.
    func hides(_ node: NodeView) -> Bool {
        guard let (entry, holder) = paneHolders[node.id], holder.node === node else { return false }
        return entry.isHidden(holder)
    }

    /// Each shown pane's controller, by its node: an owner whose update is sampled with its block
    /// (LLP 1123 D2, `OwnerBlocks.samplesOwners`).
    package var shownPanes: [UInt32: UIViewController] {
        var out: [UInt32: UIViewController] = [:]
        for entry in entries.values {
            for holder in entry.holders where !entry.isHidden(holder) && holder.view.window != nil { out[holder.node.id] = holder }
        }
        return out
    }

    package var blocks: [UInt32: (block: HostBlock, placement: BlockPlacement?)] {
        var out: [UInt32: (block: HostBlock, placement: BlockPlacement?)] = [:]
        for entry in entries.values {
            for holder in entry.holders {
                // UIKit can lay a holder out before its pane moves into it (`sync`). Its block is told once the pane is
                // in it, so that D14's writer finds the holder, the owner the kernel lays the pane out in, above the
                // pane's scrollers: told earlier, it measured them in the route's view, and nothing wrote them again
                guard holder.node.superview === holder.view else { continue }
                let bounds = entry.isHidden(holder) ? CGRect.zero : holder.view.bounds
                // In the coordinates of a reached box, whose origin is its border box's, so a pane can start above
                // or left of it; else in its container's, which carry the offset of a box that scrolls
                let rect = bounds.isEmpty ? CGRect.zero : holder.view.convert(bounds, to: entry.node.scrollView == nil && entry.node.reach != .zero ? entry.node : entry.node.container)
                out[holder.node.id] = (.size(bounds.size), BlockPlacement(rect: rect, within: entry.node.id, contentOffset: nil))
            }
        }
        return out
    }

    func remove(_ id: UInt32) {
        let request = requests.removeValue(forKey: id)
        authored[id] = nil; refusals[id] = nil
        let entry = entries.removeValue(forKey: id)
        if let entry { retire(entry) }
        children[id] = nil
        guard request != nil || entry != nil else { return }
        presenter.afterBatch { [weak self] in self?.sync() }
    }

    func reset() {
        let hadHidden = !hidden.isEmpty || !liveHidden.isEmpty
        for entry in entries.values { retire(entry) }
        entries = [:]; paneHolders = [:]; requests = [:]; authored = [:]; refusals = [:]; children = [:]; hidden = []; liveHidden = []
        if hadHidden { NodeView.scrollLayoutEpoch &+= 1 }
        syncInsets()
        if hadHidden { presenter.session?.rasters?.destinationsChanged() }
    }
}
#endif

#if os(iOS) || os(tvOS)
import UIKit

extension Presenter {
    func arrangementHides(_ node: NodeView) -> Bool {
        #if os(iOS)
        if #available(iOS 27.1, *) { return arrangements.hides(node) }
        #endif
        return false
    }
}
#endif
