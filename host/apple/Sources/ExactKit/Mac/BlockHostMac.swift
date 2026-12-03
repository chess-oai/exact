// @ref LLP 1115.002 D8.2 — a subtree of the session's page in a view of its
// own: a split's pane, a sheet's window. The host moves the subtree's node
// view into the container's view, as a dialog's is moved to the top layer,
// and gives the kernel the box it is laid out in (a containing block: a
// pane's size, or a sheet's maximum). The kernel lays the subtree out in
// that box and nothing else again, sends its frames in the box's own space
// and the box's used size, which a sheet gives its window. Where the
// container is and how it clips are AppKit's. Stage 6a's proof drives it
// (`HostBlockMacTests`); a `dialog`'s sheet is its first caller in an app
// (stage 5, SheetsMac.swift), and the split (6b) and the modal route's
// sheet (6c) are the next.
#if os(macOS)
import AppKit
import CExact

/// The view a native container shows a subtree in: flipped, as node views
/// are, clipping what overflows the block, and saying when the container
/// (a divider, a window) gave it another size.
package final class BlockView: NSView {
    package var sizeChanged: ((CGSize) -> Void)?
    /// A pass of its layout, in which AppKit also gives it a safe area changed at the same size (a toolbar shown).
    package var laidOut: (() -> Void)?
    package override func layout() {
        super.layout()
        laidOut?()
    }
    package var positionChanged: (() -> Void)?
    /// The moves of a free pointer over a window of the session's own (a
    /// popover's, a sheet's), as the page's viewport reports its window's
    /// (PageScrollView.swift): an authored ancestor out in the page hears
    /// them, though no tracking area of its own is in this window.
    package var pointerTracking: ((NSEvent) -> Void)? { didSet { updateTrackingAreas() } }
    private var pointerArea: NSTrackingArea?
    package override var isFlipped: Bool { true }
    package override init(frame: NSRect) { super.init(frame: frame); clipsToBounds = true }
    package required init?(coder: NSCoder) { nil }
    package override func updateTrackingAreas() {
        super.updateTrackingAreas()
        guard pointerTracking != nil, pointerArea == nil else { return }
        // In the active app, not only the key window: a popover need not be
        // key, and it stands in front of the page that is.
        let area = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeInActiveApp, .inVisibleRect], owner: self, userInfo: nil)
        addTrackingArea(area); pointerArea = area
    }
    package override func mouseEntered(with event: NSEvent) { pointerTracking?(event) }
    package override func mouseMoved(with event: NSEvent) { pointerTracking?(event) }
    package override func mouseExited(with event: NSEvent) { pointerTracking?(event) }
    package override func setFrameOrigin(_ newOrigin: NSPoint) {
        let old = frame.origin
        super.setFrameOrigin(newOrigin)
        if newOrigin != old { positionChanged?() }
    }
    package override func setFrameSize(_ newSize: NSSize) {
        let old = frame.size
        super.setFrameSize(newSize)
        if newSize != old { sizeChanged?(newSize) }
    }
}

/// The subtrees shown in views of their own.
package final class BlockHost {
    private weak var presenter: Presenter?
    private struct Entry {
        let node: NodeView
        /// Its authored parent's view, and the sibling that followed it.
        weak var home: NSView?
        weak var next: NSView?
        /// Its authored siblings before it as it left, nearest last, and
        /// its turn among the subtrees shown.
        var before: [Sibling] = []
        var turn = 0
        var block: HostBlock
        var placement: BlockPlacement?
        /// What its container does with its used size (a sheet sizes its window).
        var used: ((CGSize) -> Void)?
        /// It is a split's own placeholder, shown while its container has it.
        var placeholder = false
        /// Its container is a content owner (a split's pane, a sheet), whose
        /// safe area its subtree reads (LLP 1123 D9); a popover is no owner.
        var owner = true
        var insets: [CGFloat]?
    }
    private struct Sibling { weak var node: NodeView? }
    private var entries: [UInt32: Entry] = [:]
    private var turns = 0
    /// Each block's used size, as the last layout returned it.
    private(set) var used: [UInt32: CGSize] = [:]
    /// Each block root's margins when its container was last told its size.
    private var margined: [UInt32: PositionArea.Margins] = [:]
    /// Each block's rectangle in its root's coordinates (`BatchOp.blockRect`),
    /// a popover's in the page too: what a painted popover is reported by.
    private(set) var rects: [UInt32: CGRect] = [:]
    /// A block's used size changed: a sheet sizes its window from it.
    var onUsed: ((UInt32, CGSize) -> Void)?
    /// Each owner's update (LLP 1123 D2), sampled with its block and at each pass of its container's layout while
    /// `samplesOwners`: the update last taken, and those taken since `takeUpdates`. A released or destroyed owner's goes.
    /// A session made with the owner layout samples them and sends them with the blocks (`reports`); a test can set it
    /// either way.
    package var samplesOwners: Bool {
        get { sampling ?? (presenter?.session?.ownerLayout == true) }
        set { sampling = newValue }
    }
    private var sampling: Bool?
    /// The session's update as last sent (`reports`).
    private var toldSession: SessionUpdateWire?
    package private(set) var toldUpdates: [UInt32: OwnerUpdateWire] = [:]
    package private(set) var pending: [UInt32: OwnerUpdateWire] = [:]
    package func takeUpdates() -> [UInt32: OwnerUpdateWire] {
        defer { pending = [:] }
        return pending
    }
    package init(_ presenter: Presenter) { self.presenter = presenter }

    /// Whether `node`'s view lives in a container's view: a `children` op of
    /// its authored parent leaves it there.
    package func owns(_ node: NodeView) -> Bool { entries[node.id]?.node === node }

    /// The subtrees in containers of their own, in the order they were
    /// shown: the page a walk of the root does not reach.
    var shown: [NodeView] { entries.values.sorted { $0.turn < $1.turn }.map(\.node) }

    /// The block's visible port when it shares the page's window, as a detail pane or
    /// a sidebar accessory does. A sheet or popover has its own window for hit testing.
    func pagePane(holding view: NSView) -> BlockView? {
        guard !entries.isEmpty, let window = presenter?.viewport.window, view.window === window else { return nil }
        return sequence(first: view, next: { $0.superview }).first { $0 is BlockView } as? BlockView
    }

    /// Event paths keep the authored parent across a native container.
    /// A home that has disappeared ends the path.
    package func parent(of node: NodeView) -> NSView? {
        guard let entry = entries[node.id], entry.node === node else { return node.superview }
        return entry.home
    }

    /// The authored parent of a subtree in a container changed while it was there: `release` puts it under
    /// `home`, after `siblings`.
    func moveHome(of node: NodeView, to home: NSView?, after siblings: ArraySlice<NodeView> = []) {
        guard owns(node) else { return }
        entries[node.id]?.home = home
        entries[node.id]?.before = siblings.map { Sibling(node: $0) }
        entries[node.id]?.next = nil
    }

    /// The node children `home` holds, with the subtrees that left it for a
    /// container of their own back in their places: its authored children,
    /// for a reader of the tree's shape (a stack's routes). Each goes after
    /// the nearest sibling that was before it and is still there, so a
    /// sibling mounted since (a route pushed over it) comes after it.
    package func authored(_ mounted: [NodeView], in home: NSView) -> [NodeView] {
        guard !entries.isEmpty else { return mounted }
        var out = mounted
        for entry in entries.values.sorted(by: { $0.turn < $1.turn }) where entry.home === home && !out.contains(where: { $0 === entry.node }) {
            let after = entry.before.reversed().lazy.compactMap { sibling in out.firstIndex { $0 === sibling.node } }.first
            out.insert(entry.node, at: after.map { $0 + 1 } ?? 0)
        }
        return out
    }

    /// Put `node`'s subtree in `container` and lay it out in `block`; `used`
    /// hears its used size, now and whenever layout gives it another.
    /// `placeholder`: `node` is a split's own placeholder, `display: none`
    /// but where its container shows it (LLP 1116.006 D2). `owner`: its
    /// container is a content owner, not a popover (LLP 1123 D2).
    package func show(_ node: NodeView, in container: NSView, block: HostBlock, placement: BlockPlacement? = nil, owner: Bool = true,
              used: ((CGSize) -> Void)? = nil, placeholder: Bool = false) {
        guard let presenter, presenter.views[node.id] === node else { return }
        // Outside the root (a sheet, a popover, a split's pane), still this
        // presenter's theme (LLP 1121 stage 5).
        ThemeRoles.adopt(container, from: presenter.root)
        // A node of another runner may have had this id (a restart): its entry is not this node's.
        if entries[node.id]?.node !== node {
            let home = node.superview, siblings = home?.subviews ?? []
            let next = siblings.firstIndex(of: node).flatMap { $0 + 1 < siblings.count ? siblings[$0 + 1] : nil }
            // Its authored siblings, those already in containers of their own among them.
            let nodes = home.map { authored(NodeView.structural($0.subviews), in: $0) } ?? []
            let before = nodes.prefix { $0 !== node }.map { Sibling(node: $0) }
            turns += 1
            entries[node.id] = Entry(node: node, home: home, next: next, before: before, turn: turns, block: block, placement: placement, used: used,
                                     placeholder: placeholder, owner: owner)
        } else { entries[node.id]?.block = block; entries[node.id]?.placement = placement; entries[node.id]?.used = used; entries[node.id]?.placeholder = placeholder }
        if node.superview !== container {
            container.addSubview(node)
            presenter.topLayerChanged()
        }
        tellInsets(node, in: container)
        // Sample all owners residing in `container` (e.g. stacked routes in a shared split detail pane)
        // and rewrite any scrollers in `container` whose band or owner moved.
        (container as? BlockView)?.laidOut = { [weak self, weak container] in
            guard let self, let container else { return }
            var any = false
            for entry in self.entries.values where entry.node.superview === container {
                any = true
                self.sample(entry.node, in: container)
            }
            guard any else { return }
            if self.presenter?.session?.ownerLayout == true {
                if !self.pending.isEmpty { self.tell([]) }
                self.presenter?.ownerTerms.rewrite(in: container)
            }
        }
        tell([(node.id, block)], placements: [(node.id, placement)], shows: placeholder ? [(node.id, true)] : [])
        if presenter.session?.ownerLayout == true { presenter.ownerTerms.rewrite(in: container) }
    }

    /// @ref LLP 1123 D3, D9 — an owner's local insets: its container's safe
    /// area (the title bar and toolbar over a full-size content view, none in
    /// a sheet's window), told when they change, and cleared as the owner's
    /// cover, which the kernel adds to its authored padding. A container not
    /// yet in its window has none, which a pane's first resize there corrects.
    private func tellInsets(_ node: NodeView, in container: NSView) {
        guard entries[node.id]?.owner == true else { return }
        sample(node, in: container)
        let safe = container.safeAreaInsets
        let insets = [safe.top, safe.right, safe.bottom, safe.left]
        guard entries[node.id]?.insets != insets else { return }
        entries[node.id]?.insets = insets
        presenter?.session?.localInsets([(node.id, insets)])
        // Under the owner layout its update carries the band, which its content root clears (D3): no cover pads it
        guard presenter?.session?.ownerLayout != true else { return }
        let edges = HostCover.Edges(top: safe.top, right: safe.right, bottom: safe.bottom, left: safe.left)
        presenter?.covers.report("owner \(node.id)", insets.allSatisfy { $0 == 0 } ? [:] : [node.id: .edges(edges)])
    }

    /// Take an owner's update from its container where it changed since the last (`samplesOwners`).
    private func sample(_ node: NodeView, in container: NSView) {
        guard samplesOwners, entries[node.id]?.owner == true else { return }
        let update = OwnerUpdateMac.sample(container, session: presenter?.session?.view)
        guard toldUpdates[node.id] != update else { return }
        toldUpdates[node.id] = update
        pending[node.id] = update
    }

    /// A split's placeholder this shows was restyled by a commit: its shown
    /// style is asked for again, which the runner answers with nothing
    /// where it stands.
    package func showAgain(_ node: NodeView) {
        guard entries[node.id]?.node === node, entries[node.id]?.placeholder == true else { return }
        tell([], shows: [(node.id, true)])
    }

    /// The container gave the subtree another box: a divider moved, a
    /// sheet's maximum changed with its parent window.
    package func resize(_ node: NodeView, _ block: HostBlock, placement: BlockPlacement? = nil) {
        guard owns(node), entries[node.id]?.block != block || entries[node.id]?.placement != placement else { return }
        entries[node.id]?.block = block
        entries[node.id]?.placement = placement
        let container = node.superview
        if let container { tellInsets(node, in: container) }
        tell([(node.id, block)], placements: [(node.id, placement)])
        if presenter?.session?.ownerLayout == true, let container { presenter?.ownerTerms.rewrite(in: container) }
    }

    /// Give the subtree back to the page, where its authored parent has it.
    package func release(_ node: NodeView) {
        guard owns(node), let entry = entries[node.id] else { return }
        let oldContainer = node.superview
        let siblings = entry.home.map { authored(NodeView.structural($0.subviews), in: $0) } ?? []
        let following = siblings.drop { $0 !== node }.dropFirst().first { $0.superview === entry.home }
        entries[node.id] = nil
        used[node.id] = nil
        (toldUpdates[node.id], pending[node.id]) = (nil, nil)
        if entry.insets != nil, presenter?.views[node.id] === node {
            presenter?.session?.localInsets([(node.id, nil)])
            presenter?.covers.report("owner \(node.id)", [:])
        }
        if presenter?.views[node.id] === node, let home = entry.home {
            // Before the sibling that followed it, when that is still there;
            // the authored parent's next `children` op settles any other order.
            if let next = following ?? entry.next, next.superview === home { home.addSubview(node, positioned: .below, relativeTo: next) }
            else { home.addSubview(node) }
            presenter?.topLayerChanged()
        } else { node.removeFromSuperview() }
        if let oldBlock = oldContainer as? BlockView, !entries.values.contains(where: { $0.node.superview === oldBlock }) {
            oldBlock.laidOut = nil
        }
        tell([(node.id, nil)], shows: entry.placeholder ? [(node.id, false)] : [])
        if presenter?.session?.ownerLayout == true { presenter?.ownerTerms.rewrite(in: node) }
    }

    /// The batch's `block` op: a block's used size.
    func applied(_ op: BatchOp) {
        if op.payload["op"] as? String == "block" { rects[op.id] = op.blockRect } // none: no block
        guard op.payload["op"] as? String == "block", entries[op.id] != nil,
              let w = op.payload["w"] as? NSNumber, let h = op.payload["h"] as? NSNumber else { return }
        let size = CGSize(width: w.doubleValue, height: h.doubleValue)
        // Its root's margins too: a container that shows the root without them
        // (AppKit's popover) resizes when a margin is traded for content.
        let edges = entries[op.id].map { PositionArea.margins(of: $0.node) } ?? .init()
        let resized = used[op.id] != size
        guard resized || margined[op.id] != edges else { return }
        used[op.id] = size
        margined[op.id] = edges
        entries[op.id]?.used?(size)
        if resized { onUsed?(op.id, size) }
    }

    /// A subtree's root is being destroyed, its view still in its container:
    /// a sheet keeps what it showed while it leaves (SheetsMac.swift).
    var onDestroyed: ((NodeView) -> Void)?

    /// The runtime is replaced: every hosted block leaves its container and no state carries over.
    func reset() {
        for entry in entries.values {
            (entry.node.superview as? BlockView)?.laidOut = nil
            entry.node.removeFromSuperview()
        }
        entries.removeAll()
        used.removeAll()
        margined.removeAll()
        rects.removeAll()
        toldUpdates.removeAll()
        pending.removeAll()
        toldSession = nil
        turns = 0
    }

    /// Whether any block table currently tracks `id`.
    func hasEntry(_ id: UInt32) -> Bool {
        entries[id] != nil || used[id] != nil || rects[id] != nil || margined[id] != nil || toldUpdates[id] != nil || pending[id] != nil
    }

    /// The node is gone, and its block with it.
    func destroyed(_ id: UInt32) {
        if let node = entries[id]?.node { onDestroyed?(node) }
        if entries[id]?.insets != nil { presenter?.covers.report("owner \(id)", [:]) }
        entries[id] = nil; used[id] = nil; rects[id] = nil; margined[id] = nil
        (toldUpdates[id], pending[id]) = (nil, nil)
    }

    private func tell(_ blocks: [(UInt32, HostBlock?)], placements: [(UInt32, BlockPlacement?)] = [], shows: [(UInt32, Bool)] = []) {
        guard let session = presenter?.session else { return }
        session.whenIdle(bound: true) { [weak self, weak session] in
            guard let self, let session else { return }
            let reports = self.reports(session)
            if reports.isEmpty { session.apply(session.runtime.blocks(blocks, placements: placements, shows: shows)) }
            else { session.apply(session.runtime.blocks(Runtime.blockRecords(blocks, placements: placements, shows: shows) + reports)) }
        }
    }

    /// Under the owner layout, the owners' updates taken since the last telling and the session's update where it
    /// changed, framed to go with the blocks in one call, which the kernel lays out once (LLP 1123 D2). Without the owner
    /// layout no update is sent: an owner's cover still pads its root, so its band would be cleared twice.
    private func reports(_ session: ExactSession) -> Data {
        guard samplesOwners, session.ownerLayout, let presenter else { return Data() }
        let updates = takeUpdates().sorted { $0.key < $1.key }.map { ($0.key, $0.value.encode()) }
        let wire = session.view.map { presenter.sessionUpdate(of: $0) }
        let changed = wire != nil && wire != toldSession
        if changed { toldSession = wire }
        guard !updates.isEmpty || changed else { return Data() }
        return Runtime.reportRecords(updates: updates, registrations: [], session: changed ? wire?.encode() : nil)
    }
}
#endif
