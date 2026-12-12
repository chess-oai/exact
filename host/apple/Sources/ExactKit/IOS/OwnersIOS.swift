// @ref LLP 1123 D2 — session ownership and presentation crossings.
#if os(iOS) || os(tvOS)
import UIKit

/// Every node a press traversed, with the inertness rule from that side of
/// the first presentation crossing. Held identities survive no pool reuse.
struct PressPath {
    private var nodes: [(held: HeldNode, crossed: Bool, epoch: UInt64, cancellation: UInt64, inWindow: Bool)] = []
    private var openings: [() -> Bool] = []
    private let reachedTarget: Bool
    let bubbled: Bool
    var presentationsOpen: Bool { openings.allSatisfy { $0() } }

    init(from source: UIView, to target: UIView? = nil, presenter: Presenter, trackOpenings: Bool = true) {
        var at: UIView? = source, crossed = false
        while let view = at {
            if let node = view as? NodeView { nodes.append((HeldNode(node), crossed, node.pressEpoch, node.pressCancellationEpoch, node.window != nil)) }
            if view === target { break }
            if trackOpenings, let open = presenter.menus.pressLifetime(of: view) { openings.append(open) }
            let parent = presenter.pressParent(of: view)
            crossed = crossed || parent !== view.superview
            at = parent
        }
        reachedTarget = target == nil || at === target
        bubbled = crossed
    }

    func holdFeedback(_ feedback: RecognizedPress) {
        for entry in nodes { entry.held.node?.recognizedPress = feedback }
    }

    /// Focus may reparent a contact, but cannot undo a disable or inert cancellation.
    func survivesFocus(in presenter: Presenter) -> Bool {
        reachedTarget && presentationsOpen && nodes.allSatisfy { entry in
            guard let node = entry.held.live(in: presenter) else { return false }
            return node.pressCancellationEpoch == entry.cancellation && !node.disabled && !(entry.crossed ? node.authoredInert : node.inert)
        }
    }

    func isLive(in presenter: Presenter) -> Bool {
        reachedTarget && presentationsOpen && nodes.allSatisfy { entry in
            guard let node = entry.held.live(in: presenter) else { return false }
            // A node in a window when captured must still be in one.
            return node.superview != nil && (node.window != nil || !entry.inWindow) && node.pressEpoch == entry.epoch
                && !node.disabled && !(entry.crossed ? node.authoredInert : node.inert)
        }
    }
}

extension Presenter {
    /// Whether `target` is inert under the front modal dialog: neither in it nor in a top-layer box above it (LLP 1123 D2).
    func inertUnderModalDialog(_ target: NodeView) -> Bool {
        let confirmation = menus.nativeConfirmation.flatMap { menus.openModally($0) == true ? $0 : nil }
        guard let dialog = confirmation ?? dialogs.topDialog, !menus.confirmationShows(target) else { return false }
        let layer = openTopLayer
        if let boundary = layer.modal, layer.frames.contains(where: { $0.0 == dialog.id }) {
            return !layer.frames[boundary...].contains { frame in
                views[frame.0].map { logicallyWithin(target, $0) } == true
            }
        }
        return !logicallyWithin(target, dialog)
    }

    /// Whether `view` is mounted in this session: in its document, or in a
    /// presentation beside it.
    func mounts(_ view: UIView) -> Bool {
        inDocument(view) || surface(containing: view).map { $0.kind != .document } == true
    }

    /// Where a finger reaches `view`, in viewport points (the viewport's
    /// coordinates less its scrolling, as the agent's boxes are): the
    /// viewport for the document; for a presentation's content, its
    /// presentation's view within the window; over a dialog's sheet, the
    /// popover's layer there.
    func reach(of view: UIView) -> CGRect {
        let mount = port(of: view)
        guard mount !== viewport, let window = viewport.window else { return CGRect(origin: .zero, size: viewportSize) }
        let shown = mount.convert(mount.bounds, to: nil).intersection(window.bounds)
        return viewportPoints(viewport.convert(shown, from: nil))
    }

    /// Ends editing wherever the session is mounted; whether any editor resigned. A bar's search field ends
    /// through its search, which holds the end back while UIKit moves the bar into search (`HeaderSearch.resign`).
    @discardableResult
    package func endEditing(pressed view: UIView? = nil) -> Bool {
        #if os(iOS)
        // A touch in UIKit's search results leaves that search field editing.
        if let view, let results = navigation.searchResultsSurface, view.isDescendant(of: results),
           editor?.headerSearch != nil { return false }
        cancelFocusForTabMove()
        #endif
        if navigation.resignSearch() { return true }
        return presentations(includingRetiring: true).reduce(documentHost.endEditing(true)) { $1.endEditing(true) || $0 }
    }

    /// The next view reached by a touch or its listeners: the superview,
    /// except that a presented route, a dialog's sheet and a lifted popover
    /// bubble to their authored parent outside the presentation. The agent
    /// and accessibility activation take the same steps as a real touch.
    package func listenerParent(of view: UIView) -> UIView? {
        if let node = view as? NodeView, let parent = dialogs.authoredParent(of: node) { return parent }
        if let parent = menus.logicalParent(of: view) { return parent }
        if let node = view as? NodeView, navigation.routeSurfaces[node.id]?.node === node, modals.mounts(node) {
            return eventParent(of: node)
        }
        return navigation.searchResultsParent(of: view) ?? navigation.splitPlaceholderParent(of: view) ?? navigation.lifted?.parent(of: view) ?? view.superview
    }

    /// The next view a press bubbles to (`listenerParent`), through a
    /// `portal` mover's declaration (LLP 1013.002 D1).
    package func pressParent(of view: UIView) -> UIView? {
        declaredParent(of: view) ?? listenerParent(of: view)
    }

    package func authored(_ view: UIView, inside ancestor: UIView) -> Bool {
        sequence(first: view, next: listenerParent).contains { $0 === ancestor }
    }

    /// The view a press on `target`, reached from `start` (`pressParent`),
    /// must land in: the target, or, when the walk left a presentation for a
    /// logical ancestor in another mount, whose own box is not under the
    /// finger (LLP 1123 D2), the content where the press began.
    func pressBox(of target: UIView, from start: UIView) -> UIView {
        var at: UIView? = start, box: UIView?
        while let cur = at, cur !== target {
            let up = pressParent(of: cur)
            // Panel siblings stay within their parent's box. Bar items and the
            // tab accessory are held apart from it.
            if box == nil, up !== cur.superview {
                if let liftedBox = navigation.lifted?.pressBox(crossing: cur, from: start) { box = liftedBox }
                else if up !== navigation.lifted?.parent(of: cur) { box = start }
            }
            at = up
        }
        return at == nil ? target : box ?? target
    }

    /// The openings a press crosses before reaching `target`, or through
    /// the whole listener ancestry when no target is given. Capture before
    /// callbacks: closing and reopening the same view ends the old press.
    func pressLifetimes(from start: UIView, to target: UIView? = nil) -> [() -> Bool] {
        var lifetimes: [() -> Bool] = [], at: UIView? = start
        while let view = at, view !== target {
            if let open = menus.pressLifetime(of: view) { lifetimes.append(open) }
            // The openings around where the press is shown, not its declaration's.
            at = listenerParent(of: view)
        }
        return lifetimes
    }

    /// The port `view` is mounted in: its presentation's mount, or the
    /// viewport.
    func port(of view: UIView) -> UIView {
        guard let surface = surface(containing: view), surface.kind != .document else { return viewport }
        return surface.view
    }

    /// Reveals the field being edited as the keys move, unless it is in a
    /// presentation, whose editor waits for the keys to settle
    /// (`keyboardSettled`); returns whether it ran the reveal.
    @discardableResult
    func revealEditorAsTheKeysMove() -> Bool {
        guard editor.map({ !modals.mounts($0) }) ?? true else { return false }
        revealFocusedEditor()
        return true
    }

    #if !os(tvOS)
    /// The keys stopped moving: an editor in a presentation is revealed in
    /// its route once the route's blocks are told and laid out
    /// (`OwnerBlocks.revealOnceTold`), behind a slice in flight as they are.
    /// UIKit lays a medium sheet out under the keys before it grows the
    /// sheet for them, the route a point tall for a frame, and a reveal into
    /// that left the route scrolled, taking the next detent drag.
    @objc func keyboardSettled(_ n: Notification) {
        updateKeyboardEndFrame(from: n)
        refitKeyboard()
        guard keyboardShownForEditor else { return }
        owners.revealOnceTold()
    }
    #endif

    /// The authored node containing the live keyboard editor, including a projected field.
    var editor: NodeView? {
        guard let native = keyboardEditor else { return nil }
        return views.values.first(where: { $0.headerField === native }) ?? NodeView.innermost(native)
    }

    /// The keys' reveal of the field being edited (`revealEditorAsTheKeysMove`,
    /// `revealSettledEditor`). A native module's input may fill a large
    /// wrapper: reveal its caret, not that wrapper's far edge. The input keeps
    /// its own internal scrolling.
    func revealFocusedEditor() {
        guard let editor else {
            revealOwed = false
            pinnedRoom.releaseWriterHeld()
            return
        }
        // Hold the reveal while a finger drags the keyboard, whose offset is the finger's, and run it as the drag ends
        guard !interactiveKeyboardDrag else { holdReveal(); return }
        revealOwed = false
        if editor.field == nil, editor.textArea == nil,
           let native = FirstResponder.current as? UIView, let input = native as? UITextInput,
           let end = input.selectedTextRange?.end, let view = input.textInputView {
            let caret = input.caretRect(for: end)
            if !caret.isNull, !caret.isInfinite {
                let height = min(caret.height, view.bounds.height)
                let y = min(max(caret.minY, view.bounds.minY), view.bounds.maxY - height)
                let rect = native is UITextField ? view.bounds : CGRect(x: caret.minX, y: y, width: caret.width, height: height)
                reveal(editor, rect: view.convert(rect, to: editor))
                return
            }
        }
        reveal(editor)
    }

    /// Reveal after native blocks and any pending list fill have settled.
    func revealSettledEditor() {
        guard keyboardShownForEditor else { return }
        if ExactEnv.agentFreezes { revealFocusedEditor() } else { UIView.animate(withDuration: 0.25) { self.revealFocusedEditor() } }
    }
}
#endif

#if os(iOS) || os(tvOS)
/// The view whose UIKit placement orders a top-layer box (LLP 1123 D2).
package struct TopLayerBox {
    let view: UIView
    /// None: the top route presentation, which shows no box yet (its routes
    /// are mounting, or laid out empty), still begins the modal boundary.
    let frame: TopLayerFrame?
    let modal: UIViewController?
    var backdrop: (bounds: CGRect, excluding: CGRect?)? = nil
    package init(view: UIView, frame: TopLayerFrame?, modal: UIViewController?, backdrop: (bounds: CGRect, excluding: CGRect?)? = nil) {
        (self.view, self.frame, self.modal, self.backdrop) = (view, frame, modal, backdrop)
    }
}

/// Each route's root laid out in its controller's view (LLP 1123 D2): the
/// route is a content owner, and its view's bounds are its containing block
/// (LLP 1115.002 D8.2), as a pane's are on the Mac (BlockHostMac.swift).
/// The runner is told where each route a window shows is: a presented
/// route as a top-layer box, as a dialog is (`openTopLayerFrames`), and
/// any other by a placement, its block in the routes' owner's local
/// coordinates, sent with the block when either changes, so that it keeps
/// its place among its siblings.
package final class OwnerBlocks {
    unowned let presenter: Presenter
    /// What the runtime was last told, by route: its block, and its
    /// placement unless it is presented.
    private(set) var told: [UInt32: (block: HostBlock, placement: BlockPlacement?)] = [:]
    /// How the routes were last told they show against their stacks' tops,
    /// where not in their stack (`NavigationHosting.routesShown`).
    private(set) var toldShown: [UInt32: BlockShown] = [:]
    /// The given blocks told as a navigation bar's items (LLP 1141.004 D3).
    private var toldBarItems: Set<UInt32> = []
    var toldSideBars: [UInt32: UIEdgeInsets] = [:]
    /// The stacks last told they show their detail in place (`NavigationHosting.stacksInPlace`).
    private var toldInPlace: Set<UInt32> = []
    /// The split placeholder boxes last told shown (`Runner::show_split_placeholder`).
    private(set) var toldPlaceholders: Set<UInt32> = []
    /// What the runtime had been told before the last take that found something to tell, put back where the runtime
    /// refuses the call carrying that take's records (`callRefused`).
    private var beforeTake: Told?
    private var takenNativeTargets: [(name: String, previous: Data)] = []
    private var clearedPlaceholderRestyled: [UInt32] = []
    var hasBeforeTake: Bool { beforeTake != nil }
    var resetting = false
    /// The reveal of the field being edited waits for the next telling (`revealOnceTold`).
    private(set) var revealOwed = false
    /// Whether a keyboard frame transition is in flight between `keyboardWillChangeFrame` and `keyboardDidChangeFrame`/`keyboardWillHide`.
    var keyboardTransitioning = false
    /// The native changes whose sample the next telling brings (`ExactSession.nativeChange`).
    var awaiting: [PersonAct] = []
    var viewChanges = 0
    private var publishHeld = false
    /// Each block's rectangle in its root's coordinates (`BatchOp.blockRect`),
    /// as the last layout sent it: what an open popover is reported by.
    package private(set) var blockRects: [UInt32: CGRect] = [:]
    /// The block of the owner whose root `id` is laid out at `laid`, in the same coordinates: the
    /// root lies in its content root, the block less what its host clears (LLP 1123 D3), and the
    /// block is where layout places the owner.
    package func block(of id: UInt32, laid: CGRect) -> CGRect {
        guard let block = blockRects[id] else { return laid }
        return block.offsetBy(dx: laid.minX, dy: laid.minY)
    }
    /// How far in from each edge of its block each owner's root lies by its own placement with nothing cleared, top right
    /// bottom left (LLP 1123 D3, "A root its own placement sets in"), as the last batch sent it.
    package private(set) var rootOffsets: [UInt32: UIEdgeInsets] = [:]
    /// What the host clears from each owner's allocation edges for its content root, top right bottom left
    /// (`ownerCleared` ops; LLP 1123 D3, D4, D11), read by `IntoView`'s page alignment.
    package private(set) var ownerCleared: [UInt32: UIEdgeInsets] = [:]
    /// The scroller each owner registers on its top and bottom, by the owner's root, as the kernel's solve gives them
    /// (`edgeScrollers` ops; LLP 1123, the insets model's rule 4).
    package private(set) var edgeScrollers: [UInt32: (top: UInt32?, bottom: UInt32?)] = [:]
    /// Each native view's safe-area terms (`nativeTerms` ops; LLP 1123 D15), by node id.
    package private(set) var nativeTerms: [UInt32: ScrollTerms] = [:]
    private var nativeTermsTouched: Set<UInt32> = []
    package var hasTouchedNativeTerms: Bool { !nativeTermsTouched.isEmpty }
    /// Each owner root's own `additionalSafeAreaInsets` writes (`ownerWrites` ops; LLP 1123 D11), by owner root id.
    private var ownerWrites: [UInt32: (additional: UIEdgeInsets, padding: UIEdgeInsets)] = [:]
    private final class WeakController { weak var value: UIViewController?; init(_ value: UIViewController) { self.value = value } }
    private var ownerWriteControllers: [UInt32: WeakController] = [:]
    var ownerWritesDirty = false
    #if os(iOS)
    /// What the kernel last sent for each box that does not scroll: its own reach (`reach` ops) and the reach it takes as
    /// the box an owner's native container is mounted in (`holderReach` ops; LLP 1123 D13, "A box that holds an owner").
    private var boxReach: [UInt32: UIEdgeInsets] = [:], holderReach: [UInt32: UIEdgeInsets] = [:]

    /// Gives box `id` the reach that applies now: a holder's, where the kernel sent one, while UIKit's arrangement is
    /// mounted in it (`ArrangementHost.entries`), which the arrangement asks for again as it mounts and retires one,
    /// else the box's own. `holderOnly`: a holder's reach arrived, which a box with no arrangement leaves alone.
    func applyBoxReach(_ id: UInt32, holderOnly: Bool = false) {
        let mounted = if #available(iOS 27.1, *) { presenter.arrangements.entries[id] != nil } else { false }
        if holderOnly, !mounted { return }
        presenter.setReach(id, (mounted ? holderReach[id] ?? boxReach[id] : boxReach[id]) ?? .zero)
    }
    #endif
    /// Where the owner whose root `id` is laid out at `laid` lies by its own placement, in the same coordinates: its block
    /// set in by its own insets, margins and size with nothing cleared, which a change of its clearance cannot move.
    package func placed(_ id: UInt32, laid: CGRect) -> CGRect {
        block(of: id, laid: laid).inset(by: rootOffsets[id] ?? .zero)
    }
    #if os(iOS) || os(tvOS)
    /// Whether each take also samples the shown owners' updates in the pass that takes their blocks,
    /// after UIKit's layout, so a resize step's blocks, placements, bands and targets describe one
    /// native layout, taken when it is told and never while a report waits (LLP 1123 D2,
    /// "Windows"): on by default; a test can override it.
    package var samplesOwners: Bool {
        get { sampling ?? true }
        set { sampling = newValue }
    }
    private var sampling: Bool?
    /// Each shown owner's update as last taken, by its node.
    package private(set) var toldUpdates: [UInt32: OwnerUpdateIOS] = [:]
    #if DEBUG
    package var testTakeCount = 0
    #endif
    /// The updates taken since a sender last took them, each owner's latest, each compared whole with
    /// the one before, so a band or a target that moves at an unchanged size is one; an owner whose
    /// block is taken back has none. What activation sends with the blocks (`takeUpdates`).
    package private(set) var pending: [UInt32: OwnerUpdateIOS] = [:]

    /// The pending updates, taken.
    package func takeUpdates() -> [UInt32: OwnerUpdateIOS] {
        defer { pending = [:] }
        return pending
    }
    /// The session's update as last sent (`reports`).
    var toldSession: SessionUpdateWire?
    /// Monotonic epoch bumped on every batch that did not originate from `OwnersIOS.tell()`:
    /// independent content/style/layout input for iOS fitted sheets (LLP 1123 D7).
    package private(set) var contentEpoch: UInt64 = 0
    /// True while applying a batch returned by `OwnersIOS.tell()` or a block-only `Session.view()`,
    /// so `noteBatch(_:)` does not bump `contentEpoch` for a sheet drag, presentation motion, or own publication.
    private var inTell = false
    var isInTell: Bool { inTell }
    /// Owner root IDs whose containing block or keyboard report changed in the last `take(shown:)` and during the
    /// current `applyFromOwners`: under `resizes-content` the owner's content ends at the keys' top (LLP 1123 D3, D7).
    private var lastTakenResizedOwners: Set<UInt32> = []
    private var tellResizedOwners: Set<UInt32> = []
    var takenResizedOwners: Set<UInt32> { lastTakenResizedOwners }
    var currentResizedOwners: Set<UInt32> { tellResizedOwners }
    /// Tracks consecutive synchronous `tell()` passes that re-dirty a clean owner view's layout,
    /// deferring out of `CA::Transaction::commit()` if a layout/scroll oscillation ever fails to converge.
    private var tellGuard = OwnerTellGuard()
    private var deferredTellScheduled = false
    var isDeferringTell: Bool { tellGuard.deferNext }
    #if DEBUG
    /// Debug builds fail loudly if `OwnerBlocks.tell()` ever hits the synchronous self-dirtying layout
    /// oscillation breaker; tests that intentionally verify deferral set this to `false`.
    package var assertOnSelfDirtyTell = true
    #endif

    /// Whether `batch` contains only `navigationSelectedDetent` prop updates/clears, which
    /// alone must not start a fitted transaction when moving away from the fitted stop (LLP 1123 D7).
    private static func isOnlySelectedDetent(_ batch: Batch) -> Bool {
        guard !batch.ops.isEmpty else { return false }
        return batch.ops.allSatisfy { op in
            op.op == .props
                && op.props.keys.allSatisfy { $0 == "navigationSelectedDetent" }
                && op.clear.allSatisfy { $0 == "navigationSelectedDetent" }
        }
    }

    /// Called when an external input outside `Presenter.apply` changes (e.g. a native target report
    /// returning an empty batch), so fitted sheets re-evaluate (LLP 1123 D7).
    package func noteExternalInput() {
        contentEpoch &+= 1
        #if os(iOS)
        presenter.modals.refreshFittedSheets()
        presenter.dialogs.refreshFittedSheets()
        #endif
    }

    /// Called at the end of an outermost batch before deferred `afterBatch` callbacks run (`Presenter.apply`),
    /// so nested batches (such as `deliverCovers`) never cause a duplicate epoch bump.
    func noteBatch(_ batch: Batch) {
        guard !inTell, presenter.session?.coversCause == nil,
              !batch.ops.isEmpty, !Self.isOnlySelectedDetent(batch) else { return }
        contentEpoch &+= 1
    }

    /// Called after an outermost batch and its `afterBatch` callbacks finish (`Presenter.apply`).
    func refreshFittedAfterBatch() {
        #if os(iOS)
        presenter.modals.refreshFittedSheets()
        presenter.dialogs.refreshFittedSheets()
        #endif
    }

    /// Run `work` while suppressing `contentEpoch` bumps for owner-block-only applies and recording
    /// which owners resized (`resizedOwners`: their block or keyboard report changed).
    package func applyFromOwners(resizedOwners: Set<UInt32> = [], _ work: () -> Void) {
        let prevInTell = inTell
        let prevResized = tellResizedOwners
        inTell = true
        tellResizedOwners = resizedOwners
        defer {
            inTell = prevInTell
            tellResizedOwners = prevResized
        }
        work()
    }

    /// Whether `node` should skip CSS scroll anchoring and mid-list reading-anchor shifts during the
    /// current batch: true during an owner-only update whose containing owner did not resize (its block and keyboard
    /// report as told; only its safe-area band, bar chrome or placement changed). Counter-scrolling content that tracks
    /// live safe-area insets feeds straight back into UIKit's scroll-coupled bar observer and can freeze
    /// `CA::Transaction::commit()`.
    func suppressesScrollAnchoring(for node: NodeView) -> Bool {
        guard inTell else { return false }
        return !tellResizedOwners.contains { presenter.views[$0].map { node.isDescendant(of: $0) } == true }
    }

    /// Sample an owner's live `OwnerUpdateIOS` consistently across `OwnersIOS.take()` and fitted-sheet trials,
    /// including `holdsEditor` and paired-search fallback ordinary bands (LLP 1123 D2, D7).
    package func sampleOwner(controller: UIViewController, view: UIView, writeOrdinaryBand: Bool = true) -> OwnerUpdateIOS {
        var update = OwnerUpdateIOS.sample(controller: controller, view: view, session: presenter.session?.view)
        update.holdsEditor = presenter.ownsKeyboard(in: view)
        // The visible fallback list's route, while a paired search's results hide, takes the paired search rule
        // with its ordinary band, as the results do (LLP 1123, "Paired search"); the writer reads that band too
        let paired = presenter.navigation.pairedFallback(in: view)
        if let paired {
            update.band?.bottom = paired.bottom
            update.paired = .some(paired.field)
        }
        if let route = controller as? any RouteSurface {
            presenter.navigation.filterOwnerUpdate(&update, for: route, view: view, commit: writeOrdinaryBand)
        }
        if writeOrdinaryBand { view.ordinaryBand = paired.flatMap { _ in update.band } }
        var scrollFacts: [OwnerUpdateWire.ScrollFact] = []
        var consumedBands: [OwnerUpdateWire.ConsumedBand] = []
        for id in presenter.scrollers {
            guard let node = presenter.views[id], let sv = node.scrollView, sv.window != nil, sv.isDescendant(of: view),
                  ViewPresentation.controller(for: node, layout: true) === controller else { continue }
            scrollFacts.append(.init(view: id, geometry: OwnerUpdateIOS.scrollGeometry(of: sv)))
            if let c = sv.layoutConsumedBand, c.contains(where: { $0 != 0 }) {
                consumedBands.append(.init(view: id, edges: .init(top: c[0], right: c[1], bottom: c[2], left: c[3])))
            }
        }
        scrollFacts.sort { $0.view < $1.view }
        consumedBands.sort { $0.view < $1.view }
        update.scrollFacts = scrollFacts
        update.consumedBands = consumedBands
        return update
    }

    #if os(iOS)
    /// Side-bar insets beside `view` when `controller` belongs to the primary tab controller.
    func sideBars(for controller: UIViewController, in view: UIView) -> UIEdgeInsets? {
        guard !ExactEnv.authoredChrome, let tabs = presenter.navigation.tabController, controller.tabBarController === tabs else { return nil }
        let insets = tabs.barInsets(beside: view)
        return insets == .zero ? nil : insets
    }
    #endif

    /// Block and placement entry for paired search results measured in `owner`.
    func searchResultsEntry(for measured: (root: NodeView, view: UIView, block: CGRect, shown: Bool), owner: NodeView) -> (block: HostBlock, placement: BlockPlacement?) {
        let placement = measured.shown && measured.view.window != nil
            ? BlockPlacement(rect: NativeGeometry.convert(measured.block, from: measured.view, to: owner), within: owner.id)
            : told[measured.root.id]?.placement
        return (.stretch(measured.block.size), placement)
    }

    /// Sample live `OwnerUpdateIOS` for visible paired search results (LLP 1123, "Paired search").
    func sampleSearchResultsUpdate(session: ExactSession) -> (id: UInt32, update: OwnerUpdateIOS)? {
        guard let results = presenter.navigation.sampleSearchResults() else { return nil }
        var update = OwnerUpdateIOS.sample(controller: results.controller, view: results.view, session: session.view)
        update.band?.bottom = results.bottom
        update.paired = .some(results.field)
        return (results.root.id, update)
    }
    /// The scrollers to write from their terms once the batch's frames stand (`writeScrollers`): those whose terms the
    /// batch brought or withdrew, whose box it moved, whose rows it changed, and those a new scroll view or a window
    /// took kept terms for, in the order asked, with the set of them, and the buffer a drain walks.
    private var termsCame: [UInt32] = [], termsQueued: Set<UInt32> = [], draining: [UInt32] = [], termsChanged: Set<UInt32> = [], deferredTermsChanged: Set<UInt32> = []
    /// Nodes whose ancestor cover or deferred frame needs settlement in `syncCovers()` (LLP 1123 D13).
    private var coverDirty: Set<UInt32> = []

    /// The owners' updates sampled with these blocks and the session's update where it changed,
    /// framed to go with the blocks in one call, which the kernel lays out once (LLP 1123 D2;
    /// the amendment of 2026-11-29, "the insets model", rule 4).
    private func reports(_ session: ExactSession) -> Data {
        guard samplesOwners else { return Data() }
        let updates = takeUpdates().sorted { $0.key < $1.key }.map { ($0.key, $0.value.encode()) }
        let wire = session.view.map { presenter.sessionUpdate(of: $0) }
        let changed = wire != nil && wire != toldSession
        if changed { toldSession = wire }
        #if os(iOS)
        let changedTargets = ExactNativeTarget.changedWithRollback(in: session)
        takenNativeTargets = changedTargets.rollback
        let registrations = changedTargets.records
        #else
        takenNativeTargets = []
        let registrations: [Data] = []
        #endif
        guard !updates.isEmpty || changed || !registrations.isEmpty else { return Data() }
        return Runtime.reportRecords(updates: updates, registrations: registrations, session: changed ? wire?.encode() : nil)
    }
    #endif
    init(_ presenter: Presenter) { self.presenter = presenter }

    /// The batch's `block` op, one with no size taking the block away, and its `rootOffset`,
    /// `ownerCleared`, `edgeScrollers`, `ownerWrites`, `scrollportBars`, `barEdgeEffects`,
    /// `nativeTerms`, `reach`, `holderReach` and `scrollTerms` ops.
    func applied(_ op: BatchOp) {
        if op.op == .destroy {
            rootOffsets[op.id] = nil
            ownerCleared[op.id] = nil
            edgeScrollers[op.id] = nil
            nativeTerms[op.id] = nil
            nativeTermsTouched.remove(op.id)
            coverDirty.remove(op.id)
            if ownerWrites.removeValue(forKey: op.id) != nil || ownerWriteControllers[op.id] != nil {
                if let prev = ownerWriteControllers.removeValue(forKey: op.id)?.value {
                    ContributionsIOS.existing(on: prev)?.writeRoot(op.id, additional: .zero, padding: .zero)
                }
            }
            #if os(iOS)
            boxReach[op.id] = nil
            holderReach[op.id] = nil
            #endif
            return
        }
        let name = op.payload["op"] as? String
        if name == "block" { blockRects[op.id] = op.blockRect }
        if name == "rootOffset" {
            let o = (op.payload["offset"] as? [Any])?.compactMap { ($0 as? NSNumber).map { CGFloat($0.doubleValue) } }
            rootOffsets[op.id] = o?.count == 4 ? ScrollInsetsIOS.edgeInsets(o ?? []) : nil
        }
        if name == "ownerCleared" {
            let c = (op.payload["cleared"] as? [Any])?.compactMap { ($0 as? NSNumber).map { CGFloat($0.doubleValue) } }
            ownerCleared[op.id] = c?.count == 4 ? ScrollInsetsIOS.edgeInsets(c ?? []) : nil
        }
        // An owner whose block is taken back, as a route under a pushed one, keeps its registration, as UIKit keeps a
        // controller's content scroll views; the kernel registers again once it has a block (LLP 1123, rule 4)
        if name == "edgeScrollers", let edges = (op.payload["edges"] as? [Any])?.map({ ($0 as? NSNumber)?.uint32Value }), edges.count == 2 {
            edgeScrollers[op.id] = (edges[0], edges[1])
        }
        if name == "ownerWrites" {
            let a = (op.payload["additional"] as? [Any])?.compactMap { ($0 as? NSNumber).map { CGFloat($0.doubleValue) } }
            let p = (op.payload["padding"] as? [Any])?.compactMap { ($0 as? NSNumber).map { CGFloat($0.doubleValue) } }
            let add = a?.count == 4 ? ScrollInsetsIOS.edgeInsets(a ?? []) : .zero
            let pad = p?.count == 4 ? ScrollInsetsIOS.edgeInsets(p ?? []) : .zero
            ownerWrites[op.id] = (add == .zero && pad == .zero) ? nil : (add, pad)
            ownerWritesDirty = true
        }
        if name == "scrollportBars" {
            let ids = (op.payload["bars"] as? [Any])?.compactMap { ($0 as? NSNumber)?.uint32Value } ?? []
            ScrollportBars.set(Set(ids), in: presenter)
        }
        if name == "barEdgeEffects" {
            let entries = (op.payload["bars"] as? [Any])?.compactMap { item -> (bar: UInt32, edge: UIRectEdge, scroller: UInt32?)? in
                guard let arr = item as? [Any], arr.count >= 2,
                      let id = (arr[0] as? NSNumber)?.uint32Value,
                      let edgeIdx = (arr[1] as? NSNumber)?.intValue else { return nil }
                let edge: UIRectEdge
                switch edgeIdx {
                case 0: edge = .top
                case 1: edge = .right
                case 2: edge = .bottom
                case 3: edge = .left
                default: return nil
                }
                let scroller = arr.count >= 3 ? (arr[2] as? NSNumber)?.uint32Value : nil
                return (id, edge, scroller)
            } ?? []
            ControlBars.setBarEdgeEffects(entries, in: presenter)
        }
        if name == "nativeTerms" {
            nativeTerms[op.id] = ScrollTerms(reply: op.payload)
            nativeTermsTouched.insert(op.id)
        }
        #if os(iOS) || os(tvOS)
        if let name, name == "reach" || name == "holderReach" || name == "scrollTerms" { applyReach(op, name: name) }
        #endif
    }

    private func ownerController(for id: UInt32) -> UIViewController? {
        if let route = presenter.navigation.routeSurfaces[id] { return route }
        #if os(iOS)
        if #available(iOS 27.1, *), let pane = presenter.arrangements.shownPanes[id] { return pane }
        #endif
        return presenter.views[id].flatMap { ViewPresentation.controller(for: $0, layout: true) }
    }

    /// Applies pending `ownerWrites` to each owner controller's `ContributionsIOS` ledger (LLP 1123 D11).
    func syncOwnerWrites() {
        guard ownerWritesDirty || !ownerWrites.isEmpty else { return }
        ownerWritesDirty = false
        let ids = Set(ownerWrites.keys).union(ownerWriteControllers.keys)
        for id in ids {
            let wanted = ownerWrites[id]
            let prev = ownerWriteControllers[id]?.value
            let target = wanted != nil ? ownerController(for: id) : nil
            if let prev, prev !== target {
                ContributionsIOS.existing(on: prev)?.writeRoot(id, additional: .zero, padding: .zero)
                ownerWriteControllers[id] = nil
            }
            if let wanted, let target {
                ContributionsIOS.of(target).writeRoot(id, additional: wanted.additional, padding: wanted.padding)
                ownerWriteControllers[id] = WeakController(target)
            } else if wanted == nil {
                ownerWriteControllers[id] = nil
            }
        }
    }

    /// Syncs D15 iframes (`writeObscured`) and native views (`syncSafeArea`) after geometry, band,
    /// or configuration changes.
    func syncEmbeddedSafeAreas() {
        if !presenter.webNodes.isEmpty {
            for id in presenter.webNodes {
                presenter.views[id]?.syncWebObscured()
            }
        }
        guard let natives = presenter.session?.natives else { return }
        let ids = Set(nativeTerms.keys).union(nativeTermsTouched)
        nativeTermsTouched.removeAll(keepingCapacity: true)
        for id in ids {
            guard let node = presenter.views[id] else { continue }
            natives.syncSafeArea(node, terms: nativeTerms[id])
        }
    }

    /// Post-take tail shared by `tell()` and unchanged single-owner fast paths (`publish(route:)`,
    /// `publishSearchResults()`): keeps `ownerWrites` and embedded web/native safe areas synced.
    func syncAfterTake() {
        syncOwnerWrites()
        syncEmbeddedSafeAreas()
    }

    /// Marks `id` for ancestor-cover and frame settlement in `syncCovers()` (LLP 1123 D13).
    func noteCoverDirty(_ id: UInt32) {
        #if os(iOS) || os(tvOS)
        coverDirty.insert(id)
        #endif
    }

    /// Whether `id` still awaits frame or cover settlement in `writeScrollers()` this batch.
    func isDeferred(_ id: UInt32) -> Bool {
        #if os(iOS) || os(tvOS)
        termsCame.contains(id) || coverDirty.contains(id)
        #else
        false
        #endif
    }

    #if os(iOS) || os(tvOS)
    /// Recomputes `cover` bottom-up (pure layout geometry) and settles `frame`/`laidOutOrigin`
    /// top-down for every node marked dirty during the batch and its `NodeView` ancestors up to the
    /// owner view, so container and child frames stay motionless when `laidOutOrigin` absorbs bar
    /// motion. Returns only the nodes whose `frame` itself actually changed, shallowest first.
    @discardableResult
    private func syncCovers() -> [NodeView] {
        guard !coverDirty.isEmpty else { return [] }
        var affected: Set<UInt32> = []
        for id in coverDirty {
            var current = presenter.views[id]
            while let node = current, affected.insert(node.id).inserted {
                current = node.parentNode
            }
        }
        coverDirty.removeAll(keepingCapacity: true)
        let ordered = affected.compactMap { presenter.views[$0] }
            .map { (Self.depth(of: $0), $0) }
            .sorted { $0.0 > $1.0 }
        for (_, node) in ordered {
            node.storeCover(node.requiredCover())
        }
        var movedFrames: [NodeView] = []
        for (_, node) in ordered.reversed() {
            if node.applyCoverFrame(excludingChildren: affected) { movedFrames.append(node) }
        }
        return movedFrames
    }
    #endif

    /// Writes each queued scroller from its terms, the batch's frames standing (LLP 1123 D14), and those its writes ask
    /// for in turn, for at most eight passes; called again as the batch ends, for what its later passes asked for. Each
    /// pass applies every queued scroller's reach and settles ancestor cover bottom-up first so container and scroller
    /// moves land once, then writes each scroller after those it lies in so one measures its band once the scrollers
    /// above it have reached and kept their offsets. A scroller still asked for after the eighth pass is placed at its
    /// box and written with the next batch, and the session's log names it.
    func writeScrollers() {
        #if os(iOS) || os(tvOS)
        syncOwnerWrites()
        var passes = 0
        let exceeded = SafeAreaSteps.stepping { () -> Bool in
            while !termsCame.isEmpty {
                guard passes < 8 else {
                    presenter.session?.log("scroll terms: \(termsCame) still asked for after 8 passes; they are written with the next batch")
                    syncCovers()
                    for id in termsCame { if let v = presenter.views[id], let sv = v.scrollView, sv.frame != v.scrollFrame { v.movePortFirst(sv); sv.frame = v.scrollFrame; v.scrollPortChanged() } }
                    return true
                }
                passes += 1
                swap(&termsCame, &draining)
                termsQueued.removeAll(keepingCapacity: true)
                let nodes = draining.enumerated().compactMap { i, id in presenter.views[id].map { (i, Self.depth(of: $0), $0) } }
                    .sorted { ($0.1, $0.0) < ($1.1, $1.0) }
                draining.removeAll(keepingCapacity: true)
                var prepared: [(node: NodeView, state: NodeView.PreparedTerms)] = []
                prepared.reserveCapacity(nodes.count)
                for (_, _, v) in nodes {
                    if let state = v.prepareTermsReach() {
                        prepared.append((v, state))
                        noteCoverDirty(v.id)
                    }
                }
                let suppressed = prepared.compactMap { $0.state.sv as? any SafeIndicators }
                for own in suppressed { own.rewriteSuppressionDepth += 1; own.clearPendingRewrite() }
                let movedFrames = syncCovers()
                for (v, state) in prepared { v.placePreparedScroll(state) }
                // Flush UIKit's safe-area propagation only when a covering view's own `frame`
                // actually changed (not on steady bar-scroll frames where `frame` stays motionless).
                if !movedFrames.isEmpty {
                    for node in movedFrames where node.window != nil {
                        node.setNeedsLayout()
                        node.layoutIfNeeded()
                    }
                }
                for own in suppressed { own.rewriteSuppressionDepth -= 1; own.clearPendingRewrite() }
                for (v, state) in prepared { v.finishTerms(state) }
            }
            let movedFrames = syncCovers()
            if !movedFrames.isEmpty, presenter.session?.natives != nil, !nativeTerms.isEmpty || !nativeTermsTouched.isEmpty {
                for node in movedFrames where node.window != nil {
                    node.setNeedsLayout()
                    node.layoutIfNeeded()
                }
            }
            return false
        }
        if exceeded { return }
        syncEmbeddedSafeAreas()
        if !termsChanged.isEmpty {
            let changed = termsChanged
            termsChanged.removeAll(keepingCapacity: true)
            presenter.afterBatch { [weak self, weak presenter] in
                guard let self, let presenter else { return }
                if presenter.session?.view?.fitting == true {
                    self.deferredTermsChanged.formUnion(changed)
                    return
                }
                self.revealForTermsChanged(changed)
            }
        }
        #endif
    }

    #if os(iOS) || os(tvOS)
    private func revealForTermsChanged(_ changed: Set<UInt32>) {
        guard presenter.keyboardShownForEditor, let editor = presenter.editor else { return }
        guard !presenter.modals.mounts(editor) || !keyboardTransitioning else { return }
        let matching = changed.compactMap { id -> NodeView? in
            guard let node = presenter.views[id], editor.isDescendant(of: node) else { return nil }
            return node
        }
        guard !matching.isEmpty else { return }
        guard !matching.contains(where: { $0.scrollView?.scrollsItself == true }) else { return }
        if presenter.interactiveKeyboardDrag { presenter.holdReveal() } else { presenter.revealSettledEditor() }
    }
    #endif

    /// Drops `pinnedDepth`-change reveals queued during `ExactView.fit()` once `fitSession` has already revealed.
    func clearDeferredTermsChanged() {
        #if os(iOS) || os(tvOS)
        deferredTermsChanged.removeAll(keepingCapacity: true)
        #endif
    }

    /// Runs any `pinnedDepth`-change reveals deferred while `ExactView.fit()` was active.
    func finishFitReveal() {
        #if os(iOS) || os(tvOS)
        guard !deferredTermsChanged.isEmpty else { return }
        let changed = deferredTermsChanged
        deferredTermsChanged.removeAll(keepingCapacity: true)
        revealForTermsChanged(changed)
        #endif
    }

    /// The number of views above `view`: a scroller lies deeper than every scroller it lies in.
    private static func depth(of view: UIView) -> Int {
        var n = 0, at = view.superview
        while let above = at { n += 1; at = above.superview }
        return n
    }

    #if os(iOS) || os(tvOS)
    /// LLP 1123 D13, D14: the kernel's reach for a box that does not scroll (a `reach` op, or a `holderReach` op for the
    /// box an owner's container may be mounted in), or its terms for a scroller (a `scrollTerms` op), as the runtime
    /// sends them when they change (the Apple host's `emit_reach`). A box's reach is applied at once
    /// (`applyBoxReach`). A scroller's terms are kept on its node and written, reach and
    /// then insets, once the batch's frames stand and its scroll view is mounted (`writeScrollers`); withdrawn, the
    /// scroller reaches nothing and the writer lets it go (`NodeView.writeTerms`).
    private func applyReach(_ op: BatchOp, name: String) {
        guard name == "scrollTerms" else {
            let r = (op.payload["reach"] as? [Any])?.compactMap { ($0 as? NSNumber).map { CGFloat($0.doubleValue) } }
            let reach = r.flatMap { $0.count == 4 ? ScrollInsetsIOS.edgeInsets($0) : nil }
            #if os(iOS)
            if name == "holderReach" { holderReach[op.id] = reach } else { boxReach[op.id] = reach }
            applyBoxReach(op.id, holderOnly: name == "holderReach")
            #else
            if name == "reach" { presenter.setReach(op.id, reach ?? .zero) }
            #endif
            return
        }
        guard let v = presenter.views[op.id] else { return }
        let oldTerms = v.extras?.scrollTerms
        let nextTerms = ScrollTerms(reply: op.payload)
        v.more.scrollTerms = nextTerms
        // An additive reservation keeps the scroll view at the border box (`NodeView.paddingBoxInset`)
        let additive = { (terms: ScrollTerms?) in terms?.bandExtra.contains { $0 != nil } == true }
        if additive(oldTerms) != additive(nextTerms) { v.scrollPortChanged() }
        if v.scrollView != nil { write(op.id) }
        if oldTerms?.pinnedDepth != nextTerms?.pinnedDepth { termsChanged.insert(op.id) }
    }

    /// Writes scroller `id` from its terms with the batch's other scrollers (`writeScrollers`), or now outside a batch.
    func write(_ id: UInt32) {
        guard presenter.applying else { presenter.views[id]?.writeTerms(); return }
        if termsQueued.insert(id).inserted { termsCame.append(id) }
    }

    /// Whether the batch has yet to write scroller `id` (`writeScrollers`).
    func owes(_ id: UInt32) -> Bool { termsQueued.contains(id) }

    /// Whether any scroller, native view, or covered ancestor waits for a write from `writeScrollers`.
    var needsScrollerWrite: Bool { !termsCame.isEmpty || !nativeTermsTouched.isEmpty || !coverDirty.isEmpty }

    /// Rewrites D14 insets for scrollers and native views at or under `view` after `view`'s transform
    /// changes (`NodeView.applyTransform`), since UIKit's band overlap depends on the transform chain.
    func transformChanged(_ view: NodeView) {
        guard !presenter.scrollers.isEmpty || !nativeTerms.isEmpty else { return }
        guard view.scrollView != nil || !view.subviews.isEmpty || nativeTerms[view.id] != nil else { return }
        var affected: [NodeView] = []
        for id in presenter.scrollers {
            guard let node = presenter.views[id],
                  node.extras?.scrollTerms != nil,
                  node.scrollView != nil,
                  node === view || node.isDescendant(of: view) else { continue }
            affected.append(node)
        }
        var nativeMoved = false
        if !nativeTerms.isEmpty {
            for id in nativeTerms.keys {
                guard let node = presenter.views[id], node === view || node.isDescendant(of: view) else { continue }
                nativeTermsTouched.insert(id)
                nativeMoved = true
            }
        }
        if presenter.applying {
            for node in affected { write(node.id) }
            return
        }
        if affected.count > 1 { affected.sort { Self.depth(of: $0) < Self.depth(of: $1) } }
        for node in affected { node.writeTerms() }
        if nativeMoved { syncEmbeddedSafeAreas() }
    }
    #endif

    /// Every route controller a stack holds, including a leaving transition's controller until it finishes.
    private func stackRoutes(of stack: UIViewController, presented: Bool) -> [(route: any RouteSurface, view: UIView, presented: Bool)] {
        var controllers = stack.stackRoutes
        if let leaving = (stack as? UINavigationController)?.transitionCoordinator?.viewController(forKey: .from),
           !controllers.contains(where: { $0 === leaving }) { controllers.append(leaving) }
        return controllers.compactMap { controller in
            guard let route = controller as? any RouteSurface, let view = route.bootSurface ?? route.viewIfLoaded,
                  presenter.views[route.node.id] === route.node else { return nil }
            return (route, view, presented)
        }
    }

    /// Every route controller across primary and presented stacks, including leaving transition controllers.
    var navigationRoutes: [(route: any RouteSurface, view: UIView, presented: Bool)] {
        presenter.navigation.primaryStacks.flatMap { stackRoutes(of: $0, presented: false) }
            + presenter.modals.navigations.flatMap { stackRoutes(of: $0, presented: true) }
    }

    /// Every shown owner's view, held and leaving routes included: the views whose layout a tell can dirty
    var shownOwnerViews: [UIView] {
        var views = presenter.dialogs.containingBlocks.compactMap { presenter.dialogs.ownerView(for: $0.0) }
        views += navigationRoutes.map(\.view).filter { $0.window != nil && !block(in: $0).isEmpty }
        views += presenter.navigation.splitPlaceholders.filter { $0.shown && !block(in: $0.view).isEmpty }.map(\.view)
        #if os(iOS)
        if #available(iOS 27.1, *) {
            for (id, holder) in presenter.arrangements.shownPanes where presenter.arrangements.blocks[id] != nil {
                views.append(holder.view)
            }
        }
        #endif
        return views
    }

    /// Every route a navigation holds, the primary stacks' first and each
    /// presentation's after, bottom to top; in each stack in its order, the
    /// route a pop is taking away last until the transition ends. Each with
    /// its controller's view, its block in that view's coordinates, and
    /// whether a window shows that view: a route under a pushed one, or in a
    /// tab not selected, is out of the window.
    func routes() -> [(route: any RouteSurface, view: UIView, block: CGRect, shown: Bool, presented: Bool)] {
        return presenter.navigation.primaryStacks.flatMap { routes(of: $0, presented: false) }
            + presenter.modals.navigations.flatMap { routes(of: $0, presented: true) }
    }

    /// A stack's routes: a navigation controller's, or a plain tab's one route.
    private func routes(of stack: UIViewController, presented: Bool) -> [(route: any RouteSurface, view: UIView, block: CGRect, shown: Bool, presented: Bool)] {
        stackRoutes(of: stack, presented: presented).map { route, view, presented in
            let block = self.block(in: view)
            route.fitContentViewport(in: block)
            return (route, view, block, view.window != nil && !block.isEmpty, presented)
        }
    }

    /// A native route keeps its controller's bounds and avoids only its own keyboard.
    /// Authored chrome keeps the document's allocation.
    package func block(in view: UIView) -> CGRect {
        var block = view.bounds
        if ExactEnv.authoredChrome, let document = presenter.navigation.container, view.isDescendant(of: document) {
            let end = view.convert(CGPoint(x: 0, y: document.bounds.height), from: document).y
            block.size.height = max(0, min(block.height, end - block.minY))
        }
        return block
    }

    /// Each presented route a window shows; the top live modal stack's
    /// first box begins its boundary. Retiring routes remain visible but
    /// claim no modal boundary (LLP 1123 D2).
    var presented: [TopLayerBox] {
        let top = presenter.modals.topNavigation
        var boxes = presenter.modals.navigations.flatMap { nav in
            let backdrop = (nav === top ? nav.parent?.presentationController : nil)
                .flatMap { NativeGeometry.sheetBackdrop(of: $0, in: presenter.viewport) }
                .map { (presenter.viewportPoints($0.bounds), $0.excluding.map(presenter.viewportPoints)) }
            return routes(of: nav, presented: true).filter(\.shown).map { route in
                TopLayerBox(view: route.view,
                            frame: (route.route.node.id, presenter.viewportPoints(NativeGeometry.convert(route.block, from: route.view, to: presenter.viewport)), nil),
                            modal: nav === top ? nav : nil, backdrop: backdrop)
            }
        }
        if let top, !boxes.contains(where: { $0.modal === top }) { boxes.append(TopLayerBox(view: top.view, frame: nil, modal: top)) }
        return boxes
    }

    /// `act`, a native change's (`ExactSession.nativeChange`), ends once the next telling after UIKit's layout has
    /// told what the change brought, or found it unchanged; a newer change's act takes over from an older one's.
    package func awaitSample(_ act: PersonAct?) {
        guard let act, let session = presenter.session else { return }
        for older in awaiting { session.releaseAct(older) }
        awaiting = [act]
        DispatchQueue.main.async { [weak self] in self?.publish() }
    }

    /// UIKit may report several routes while a viewport change lays out its containers.
    package func beginViewChange() { viewChanges += 1 }
    package func endViewChange() {
        viewChanges -= 1
        if viewChanges == 0, publishHeld {
            publishHeld = false
            publish()
        }
    }

    /// Gives each route a window shows its block, and an ordinary one its
    /// placement. A route out of the window keeps what it had; a route no
    /// navigation holds gives its block back. Waits for a batch being
    /// applied, as `fit` does, and for a slice in flight (`whenIdle`), and
    /// samples what to tell when it tells it, so a report that waited tells
    /// what is current, and the ones behind it what changed since: none.
    package func publish() {
        guard !resetting, !presenter.resetting else { return } // (a sheet a reset dismisses is the old tree's: never told the runtime replacing it)
        if viewChanges > 0 { publishHeld = true; return }
        presenter.nativeGeometry.changed()
        if presenter.applying {
            presenter.afterBatch { [weak self] in self?.publish() }
            return
        }
        presenter.session?.whenIdle { [weak self] in
            guard let self else { return }
            if presenter.applying { publish() } else { tell() }
        }
    }

    /// What changed since the runtime was last told, told now.
    private func tell() {
        guard viewChanges == 0, !resetting, !presenter.resetting, let session = presenter.session, session.state != .destroyed else { return }
        // A callback the runtime waits on can make no runtime call: tell
        // once it returns, as `ExactView.fit` resizes then
        if Owner.shared.isServingMain {
            DispatchQueue.main.async { [weak self] in self?.publish() }
            return
        }
        if tellGuard.deferNext {
            if !deferredTellScheduled {
                deferredTellScheduled = true
                DispatchQueue.main.async { [weak self] in
                    guard let self else { return }
                    self.deferredTellScheduled = false
                    self.tellGuard.resumeAfterAsync()
                    self.publish()
                }
            }
            return
        }
        // The native change awaiting this sample ends once what it brought has landed
        let act = awaiting.popLast()
        session.resumeAct(act) {
            let records = takeChanges(shown: true)
            if !records.isEmpty {
                let resized = lastTakenResizedOwners
                let batch = session.runtime.blocks(records)
                let refused = batch.refused || batch.held || batch.busy
                if refused {
                    callRefused()
                    tellGuard.recordEmptyOrRefused()
                } else {
                    callCommitted()
                }
                let cleanOwners = refused ? [] : shownOwnerViews.filter { !$0.layer.needsLayout() }
                tellGuard.depth += 1
                defer { tellGuard.depth -= 1 }
                applyFromOwners(resizedOwners: resized) { session.applyUnlessEmpty(batch, scrolled: true) }
                syncAfterTake()
                if !refused {
                    let selfDirtied = cleanOwners.contains(where: { $0.layer.needsLayout() })
                    if tellGuard.recordTell(selfDirtied: selfDirtied) {
                        session.log("owners: deferred self-dirtying layout tell after \(tellGuard.streak) consecutive passes")
                        #if DEBUG
                        if assertOnSelfDirtyTell {
                            assertionFailure("OwnerBlocks.tell() hit \(tellGuard.streak) consecutive self-dirtying layout passes")
                        }
                        #endif
                    }
                }
            } else {
                tellGuard.recordEmptyOrRefused()
                syncAfterTake()
            }
        }
        revealIfOwed()
    }

    /// Sample after UIKit has established containing bounds. A pending fill keeps
    /// its deferred report, which samples again when that fill lands. `shown`:
    /// with how routes show against their stacks' tops (claim kind 23), which
    /// `exact_host_covers` takes and `exact_view` refuses; without, a change
    /// of it is told at the next publication.
    func takeChanges(shown withShown: Bool = false) -> Data {
        let before = toldState
        var records = Data()
        #if os(iOS) || os(tvOS)
        // Exact's reactions to the owners' ledgers, which sampling applies, wait until the take has
        // recorded what it sampled, so one that publishes takes again after it, never within it
        if samplesOwners {
            SafeAreaSteps.stepping { records = take(shown: withShown) }
        } else {
            records = take(shown: withShown)
        }
        #else
        records = take(shown: withShown)
        #endif
        if records.isEmpty {
            beforeTake = nil
            takenNativeTargets = []
            if !clearedPlaceholderRestyled.isEmpty {
                presenter.navigation.restorePlaceholderRestyled(clearedPlaceholderRestyled)
                clearedPlaceholderRestyled = []
            }
        } else {
            beforeTake = before
        }
        return records
    }

    /// The call that carried the last take's records was refused before it changed anything (`Batch.refused`; LLP 1123
    /// D2): the runtime was told none of them, so what had been told before the take stands, and the next telling takes
    /// them again. It is not told again at once: a refusal answers what the host sent, which sent again would be
    /// refused again.
    package func callRefused() {
        lastTakenResizedOwners = []
        if !clearedPlaceholderRestyled.isEmpty {
            presenter.navigation.restorePlaceholderRestyled(clearedPlaceholderRestyled)
            clearedPlaceholderRestyled = []
        }
        #if os(iOS)
        if !takenNativeTargets.isEmpty {
            if let session = presenter.session { ExactNativeTarget.restore(takenNativeTargets, in: session) }
            takenNativeTargets = []
        }
        #endif
        guard let before = beforeTake else { return }
        beforeTake = nil
        toldState = before
        #if os(iOS)
        presenter.modals.rollbackFittedPublications()
        presenter.modals.rollbackClearedFitUnsettled()
        presenter.dialogs.rollbackFittedPublications()
        presenter.dialogs.rollbackClearedFitUnsettled()
        #endif
    }

    /// Confirm the last `takeChanges()` call succeeded (not refused), dropping saved rollback state.
    package func callCommitted() {
        beforeTake = nil
        takenNativeTargets = []
        clearedPlaceholderRestyled = []
        #if os(iOS)
        presenter.modals.commitFittedPublications()
        presenter.modals.commitClearedFitUnsettled()
        presenter.dialogs.commitFittedPublications()
        presenter.dialogs.commitClearedFitUnsettled()
        #endif
    }

    /// Everything a take compares with what the runtime was last told.
    private struct Told {
        var blocks: [UInt32: (block: HostBlock, placement: BlockPlacement?)]
        var shown: [UInt32: BlockShown]
        var barItems: Set<UInt32>
        var sideBars: [UInt32: UIEdgeInsets]
        var inPlace: Set<UInt32>
        var placeholders: Set<UInt32>
        #if os(iOS) || os(tvOS)
        var updates: [UInt32: OwnerUpdateIOS]
        var pending: [UInt32: OwnerUpdateIOS]
        var session: SessionUpdateWire?
        #endif
    }
    private var toldState: Told {
        get {
            #if os(iOS) || os(tvOS)
            Told(blocks: told, shown: toldShown, barItems: toldBarItems, sideBars: toldSideBars, inPlace: toldInPlace,
                 placeholders: toldPlaceholders, updates: toldUpdates, pending: pending, session: toldSession)
            #else
            Told(blocks: told, shown: toldShown, barItems: toldBarItems, sideBars: toldSideBars, inPlace: toldInPlace, placeholders: toldPlaceholders)
            #endif
        }
        set {
            (told, toldShown, toldBarItems, toldSideBars, toldInPlace, toldPlaceholders) = (newValue.blocks, newValue.shown, newValue.barItems, newValue.sideBars, newValue.inPlace, newValue.placeholders)
            #if os(iOS) || os(tvOS)
            (toldUpdates, pending, toldSession) = (newValue.updates, newValue.pending, newValue.session)
            #endif
        }
    }

    private func take(shown withShown: Bool) -> Data {
        lastTakenResizedOwners = []
        guard !resetting, !presenter.resetting, !presenter.applying,
              !Owner.shared.isServingMain, let session = presenter.session,
              session.state != .destroyed, !session.fillInFlight else { return Data() }
        #if DEBUG
        testTakeCount &+= 1
        #endif
        let collected = collectBlocks()
        let now = collected.now
        let sideBars = collected.sideBars
        var fitUnsettled = collected.fitUnsettled
        let fitAdopts = collected.fitAdopts
        let placeholderShows = collected.placeholderShows
        toldPlaceholders = collected.shownPlaceholders
        clearedPlaceholderRestyled = presenter.navigation.clearPlaceholderRestyled()
        #if os(iOS) || os(tvOS)
        var sampled = collected.sampled
        // The results' band is their ordinary band, and a paired search receives there (LLP 1123, "Paired search")
        if samplesOwners, let sampledResults = sampleSearchResultsUpdate(session: session) {
            sampled[sampledResults.id] = sampledResults.update
        }
        #endif
        #if os(iOS)
        if samplesOwners {
            var seenUnsettled = Set(fitUnsettled.map(\.0))
            for id in presenter.modals.takeClearedFitUnsettled() where seenUnsettled.insert(id).inserted && presenter.views[id] != nil {
                fitUnsettled.append((id, false))
            }
            for id in presenter.dialogs.takeClearedFitUnsettled() where seenUnsettled.insert(id).inserted && presenter.views[id] != nil {
                fitUnsettled.append((id, false))
            }
        }
        #endif
        var blocks: [(UInt32, HostBlock?)] = [], placements: [(UInt32, BlockPlacement?)] = []
        for (id, entry) in now {
            if told[id]?.block != entry.block { blocks.append((id, entry.block)) }
            if told[id]?.placement != entry.placement { placements.append((id, entry.placement)) }
        }
        var keysMoved = Set<UInt32>()
        #if os(iOS) || os(tvOS)
        if samplesOwners {
            for (id, update) in sampled where toldUpdates[id] != update {
                pending[id] = update
                if toldUpdates[id]?.keyboard != update.keyboard { keysMoved.insert(id) }
            }
            for id in Array(pending.keys) where now[id] == nil { pending[id] = nil }
            toldUpdates = sampled
        }
        #endif
        // A block taken back forgets its placement with it
        blocks += told.keys.filter { now[$0] == nil && presenter.views[$0] != nil }.map { ($0, nil) }
        told = now
        // A bar item's block is told as one; one taken back is none
        let items = collected.barItems
        let barItems = items.subtracting(toldBarItems).map { ($0, true) }
            + toldBarItems.subtracting(items).filter { presenter.views[$0] != nil }.map { ($0, false) }
        toldBarItems = items
        let given = Set(blocks.compactMap { id, block in block == nil ? nil : id })
        lastTakenResizedOwners = given.union(keysMoved)
        let sideChanges = Set(sideBars.keys).union(toldSideBars.keys).compactMap { id -> (UInt32, (CGFloat, CGFloat))? in
            guard sideBars[id] != toldSideBars[id] || given.contains(id), presenter.views[id] != nil else { return nil }
            let sides = sideBars[id] ?? .zero
            return (id, (sides.left, sides.right))
        }
        toldSideBars = sideBars
        #if os(iOS) || os(tvOS)
        let updates = reports(session)
        #else
        let updates = Data()
        #endif
        let (inPlace, nowInPlace) = stacksInPlace()
        guard withShown else {
            if !shownChanges().isEmpty || !inPlace.isEmpty { publish() }
            return Runtime.blockRecords(blocks, placements: placements, shows: placeholderShows, barItems: barItems, sideBars: sideChanges, fitUnsettled: fitUnsettled, fitAdopts: fitAdopts) + updates
        }
        let shown = shownChanges()
        toldShown = visibilityClaims()
        toldInPlace = nowInPlace
        return Runtime.blockRecords(blocks, placements: placements, shows: placeholderShows, shown: shown, inPlace: inPlace, barItems: barItems, sideBars: sideChanges, fitUnsettled: fitUnsettled, fitAdopts: fitAdopts) + updates
    }

    /// The stacks that show their detail in place, and how that changed since it was last told, a stack no split holds
    /// any more told off (LLP 1123, "A route in place of another").
    func stacksInPlace() -> (changes: [(UInt32, Bool)], now: Set<UInt32>) {
        #if os(iOS) || os(tvOS)
        guard samplesOwners else { return ([], []) }
        let now = presenter.navigation.stacksInPlace
        let changes = toldInPlace.symmetricDifference(now).filter { presenter.views[$0] != nil }.map { ($0, now.contains($0)) }
        return (changes, now)
        #else
        return ([], [])
        #endif
    }

    /// How the routes with a block show against their stacks' tops, where
    /// that changed since it was last told (`NavigationHosting.routesShown`).
    private func shownChanges() -> [(UInt32, BlockShown)] {
        let shown = visibilityClaims()
        return Set(toldShown.keys).union(shown.keys).compactMap { id in
            guard toldShown[id] != shown[id], presenter.views[id] != nil else { return nil }
            return (id, shown[id] ?? .inStack)
        }
    }

    func visibilityClaims() -> [UInt32: BlockShown] {
        var shown = presenter.navigation.routesShown.filter { told[$0.key] != nil }
        for id in presenter.navigation.searchCoveredNodes { shown[id] = .under }
        return shown
    }

    private func revealIfOwed() {
        // Reveal against the blocks just told, after their pending fill
        if revealOwed {
            revealOwed = false
            presenter.revealSettledEditor()
        }
    }

    /// Reveals the editor once the routes' current blocks are told,
    /// after a pending list fill (`keyboardSettled`).
    func revealOnceTold() {
        revealOwed = true
        publish()
    }

    /// Where an ordinary route's block is shown, in the local coordinates
    /// of the routes' owner (`Scrolled::place`), which holds the native
    /// container the route is in, as it holds the route in the document. A
    /// tab's panel does not hold its route in UIKit, so the panel's own
    /// transform and place move nothing UIKit shows, and conversion to the
    /// owner crosses only UIKit's containers, which neither turn nor skew
    /// what they hold: the rectangle is exact, where one converted into a
    /// turned panel would be its bounding box. The conversion leaves out
    /// the owner's transform and every ancestor's, which the runner applies
    /// itself. None while the owner is not in the window.
    func placement(of route: any RouteSurface, block: CGRect, in view: UIView) -> BlockPlacement? {
        guard let owner = presenter.navigation.container, owner.window != nil, owner.window === view.window else { return nil }
        return BlockPlacement(rect: NativeGeometry.convert(block, from: view, to: owner), within: owner.id, contentOffset: route.contentViewport?.contentOffset)
    }

    /// The runtime is being replaced: the routes `teardown` takes down were
    /// the old runtime's, which is not told, and the new one knows no block.
    func reset(_ teardown: () -> Void) {
        for act in awaiting { presenter.session?.cancelAct(act) }
        awaiting = []
        resetting = true
        teardown()
        resetting = false
        told = [:]
        toldShown = [:]
        toldBarItems = []
        toldSideBars = [:]
        toldInPlace = []
        toldPlaceholders = []
        beforeTake = nil
        takenNativeTargets = []
        clearedPlaceholderRestyled = []
        blockRects = [:]
        for (id, held) in ownerWriteControllers {
            if let controller = held.value {
                ContributionsIOS.existing(on: controller)?.writeRoot(id, additional: .zero, padding: .zero)
            }
        }
        ownerWrites = [:]
        ownerWriteControllers = [:]
        ownerWritesDirty = false
        nativeTerms = [:]
        nativeTermsTouched = []
        rootOffsets = [:]
        ownerCleared = [:]
        edgeScrollers = [:]
        #if os(iOS)
        boxReach = [:]
        holderReach = [:]
        #endif
        #if os(iOS) || os(tvOS)
        toldUpdates = [:]
        pending = [:]
        toldSession = nil
        termsCame.removeAll()
        termsQueued.removeAll()
        draining.removeAll()
        termsChanged.removeAll()
        deferredTermsChanged.removeAll()
        coverDirty.removeAll()
        #endif
        revealOwed = false
        publishHeld = false
        keyboardTransitioning = false
        lastTakenResizedOwners = []
        tellResizedOwners = []
        tellGuard.reset()
        deferredTellScheduled = false
    }
}

extension Presenter {
    /// Open top-layer boxes in UIKit's paint order, back to front (LLP
    /// 1123 D2). A popover's current host decides which sheet it is above:
    /// one opened earlier or outside the dialog stays beneath its card.
    /// The last modal boundary leaves only it and what is above it live.
    package var openTopLayer: TopLayerGeometry {
        let boxes = navigation.topLayerBoxes + owners.presented + dialogs.presented + menus.presented.map {
            // Reported by its block, the viewport's (stage 14 B), as a dialog's sheet is.
            TopLayerBox(view: $0, frame: ($0.id, $0.topLayerFrame(in: viewport, containingBlock: owners.blockRects[$0.id]), nil), modal: nil)
        }
        func path(_ view: UIView) -> [Int] {
            var path: [Int] = [], at = view
            while let parent = at.superview {
                let siblings = NodeView.hitOrder(parent.subviews).reversed()
                path.append(siblings.enumerated().first { $0.element === at }?.offset ?? 0)
                at = parent
            }
            return Array(path.reversed())
        }
        // A presentation not in the window yet is above what presents it.
        func place(_ box: TopLayerBox) -> [Int] {
            guard box.view.window == nil, let presenting = box.modal?.presentingViewController?.viewIfLoaded else { return path(box.view) }
            return path(presenting) + [Int.max]
        }
        let ordered = boxes.enumerated().map { (box: $0.element, path: place($0.element), index: $0.offset) }.sorted {
            $0.path == $1.path ? $0.index < $1.index : $0.path.lexicographicallyPrecedes($1.path)
        }.map(\.box)
        let frames = ordered.compactMap(\.frame)
        let topModal = ordered.last { $0.modal != nil }?.modal
        let modal = topModal.flatMap { controller in
            ordered.firstIndex { $0.modal === controller }.map { at in ordered[..<at].filter { $0.frame != nil }.count }
        }
        let backdrop = ordered.last { $0.modal === topModal && $0.modal != nil }.flatMap { box -> TopLayerBackdrop? in
            guard let id = box.frame?.0, let region = box.backdrop else { return nil }
            return (id, region.bounds, region.excluding)
        }
        if let confirmation = menus.nativeConfirmation {
            return (frames + [(confirmation.id, CGRect.zero, nil)], menus.openModally(confirmation) == true ? frames.count : modal, menus.openModally(confirmation) == true ? nil : backdrop)
        }
        return (frames, modal, backdrop)
    }
    package var openTopLayerFrames: [(UInt32, CGRect)] { openTopLayer.frames.map { ($0.0, $0.1) } }

    /// A rectangle in the viewport's coordinates, less its scrolling: where
    /// a person sees it in the viewport, as the runner reads a top-layer box.
    package func viewportPoints(_ rect: CGRect) -> CGRect {
        rect.offsetBy(dx: -viewport.pageOrigin.x, dy: -viewport.pageOrigin.y)
    }
}
#endif
