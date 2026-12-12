// A virtualized list's retired rows lend their views to the rows it builds
// next (LLP 1050.000's reuse, host side). The runner never reuses a view id
// (`runner/src/instance/collection/api.rs`): a row it retires is destroyed
// and the next is created under new ids. Building a row's views costs most
// of a row in UIKit — making each view and moving it into the window, where
// every view is visited again (traits, tint, registration) — and destroying
// one costs the same walk out. So a collection row whose whole subtree the
// batch destroys is parked instead: its views stay where they were, the root
// hidden, each one forgotten by the presenter and reset (`recycle`). A later
// row created in a batch, under a collection list, with the same shape (the
// kinds and child counts, in order) takes the parked views under its new ids
// (`rebind`) and applies its create ops to them. A parked tree never leaves
// its list, so nothing moves in or out of the window.
//
// The reset contract, what a reused view must not carry from its last row:
// - identity: the presenter's maps and indexes for the old id (`release`,
//   the destroy path's own), autofocus, the ChromeIndex's names;
// - props (cleared, so a prop the new row lacks is absent), style (replaced
//   whole by the create op), handlers (assigned; their recognizers follow);
// - geometry and presentation: frame, transform, translate/scale/rotate,
//   opacity, hidden; `content`; the create's frame and present ops set them;
// - paint: the text raster, paragraph and inline runs (the new row's
//   `paragraph` op sets its own), column fragments and rules, layout caches,
//   the live-region text and layer bitmap; raster images, their sublayers
//   and loads (the generation moves, so no completion lands); the symbol's
//   key (its size is reported again for the new id), keeping the glyph view
//   unless the new node shows no symbol;
// - input and accessibility: interaction enabled, the element, traits,
//   label, value, hint, identifier, hidden-elements, all set again by props;
// - motion: an `svg`'s scene layers and every Core Animation spec the view
//   ran (the presenter's `svg` and `boxAnimations` forget them on release),
//   so no animation of the old row plays on the new one (LLP 1055 D8; the
//   new row's scene op starts its own). SVG elements are not views: an `svg`
//   parks as one leaf.
// - identity (LLP 1068 §4.9): the view's `incarnation`, zeroed when it
//   parks, before the reset, and a never-used one issued at the take, in
//   the batch that installs its props and handlers; an asynchronous
//   callback captures it and is dropped when it changed.
// Heavy leaves (LLP 1068 §4.0): a video, web view, native-module view,
// canvas, input or text area with no node children is a hole in its row's
// shape. The row's other views park; the leaf is destroyed as any destroy
// goes, before they park, and the next row's leaf is built fresh by its
// create op. A material's effect view is dropped at park and made again
// from the next row's props and style (§4.1). Nothing heavy is reused. A
// native button is a control but not heavy: at rest it parks with its
// `UIButton`, which the next row's sync takes back and configures only
// where its face differs (`ControlHost.parks`).
// What makes a view ineligible instead of reset: a kind other than plain
// boxes, text, images, buttons, `svg`s, waiting scrolls and heavy leaves; a
// live UIScrollView other than an inner list or carousel at rest (LLP 1068
// §4.2.1, a `list` or `scroll` in the row); a platform subview other than the
// node's glyph, its material, its clip box or an untouched `MenuButton`
// overlay (dropped at park and rebuilt by `MenuHost.sync`); a placement;
// gesture recognizers or
// interactions (menus, reorder handles, drags) other than a context menu's
// or a drag source's at rest (LLP 1021 §5.1, LLP 1094.000 D4, `contextual`); a press, drag or swipe in
// progress, or a projected swipe row; focus, a focus ring, editing, a
// pending focus — on a heavy leaf too; flow shapes, a context transform, a
// pending scroll; a view kept by a modal's retiring root; a subtree node
// the batch does not destroy (it may be moving elsewhere).
// While VoiceOver or Switch Control runs nothing parks: its cursor stays on
// the element it was on, never on a view that is now another row.
#if os(iOS) || os(tvOS)
import UIKit

final class NodePool {
    unowned let presenter: Presenter
    init(_ presenter: Presenter) {
        self.presenter = presenter
        // Memory pressure takes every parked tree (LLP 1068 §6).
        memory = NotificationCenter.default.addObserver(forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main) { [weak self] _ in
            self?.reset()
        }
    }
    deinit { if let memory { NotificationCenter.default.removeObserver(memory) } }
    private var memory: NSObjectProtocol?

    /// Parked trees by shape, each in preorder with its root first and a
    /// hole (nil) for each heavy leaf, the sources its images showed (a tree
    /// showing the new row's symbols again sets no image: UIKit resolves
    /// each one it is given), and when it parked.
    /// `list`: an inner list's card, parked under that list's view (LLP 1068
    /// §4.2.1), counted apart from the rows.
    private struct Tree { let views: [NodeView?]; let images: String; let parked: UInt64; var list: ObjectIdentifier? = nil }
    private var parked: [String: [Tree]] = [:]
    private var roots = Set<ObjectIdentifier>()
    private var parkedLayers = Set<ObjectIdentifier>()
    private(set) var count = 0
    private var generation: UInt64 = 0
    /// Enough for the rows one report retires before the next builds: a
    /// dragged scroll indicator passes a port of rows and its lead in a
    /// frame, about 20 of a chat's bubbles (8 evicted most of them).
    static let perShape = 32, capacity = 64
    /// Cards parked under inner lists (LLP 1068 §4.2.1): per list and in all.
    static let perList = 12, innerCapacity = 96
    private(set) var innerCount = 0
    static let kinds: Set<String> = ["view", "text", "image", "button", "scroll", "svg"]
    /// Kinds whose live scroll view parks as an inner list (LLP 1068 §4.2.1).
    static let scrollers: Set<String> = ["list", "scroll"]
    /// Kinds whose platform view is heavy: a row pools around them (LLP 1068 §4.0).
    /// A 2D canvas (`canvas2d`, LLP 1056 D10) is one until stage 3 pools its
    /// bitmap: its view and replayer go with the row's node, and the next
    /// row's canvas is a new view drawn by its own lifetime's lists. A
    /// control (a switch, a checkbox, a select, a slider, a date, LLP
    /// 1069.011.000 D8) is one too: its node and its `UIControl` go as an
    /// unpooled control goes, and the next row's is built fresh, so no
    /// value, touch or callback crosses rows. A native button at rest holds
    /// none of those and parks with its `UIButton` (`button`).
    static let leaves: Set<String> = ["video", "iframe", "native", "canvas", "canvas2d", "input", "textarea", "control"]
    /// A native button's shape: a control that parks with its `UIButton`
    /// (`ControlHost.parks`), not a hole.
    static let button = "button*"
    /// What `state` reports (LLP 1068 §6): parks, takes, evictions, and the
    /// heavy leaves destroyed at a park and built at a take, by kind.
    private(set) var parks = 0, takes = 0, evictions = 0
    private(set) var leavesDropped: [String: Int] = [:], leavesBuilt: [String: Int] = [:]

    /// The last incarnation issued (LLP 1068 §4.9); zero is never issued.
    private static var issued: UInt64 = 0
    static func issue() -> UInt64 { issued += 1; return issued }

    private var batch: Batch?
    private var destroyed: Set<UInt32>?
    private var retiringLayers: Set<ObjectIdentifier>?
    private var created: (kind: [UInt32: String], children: [UInt32: [UInt32]], parent: [UInt32: UInt32], image: [UInt32: String], scrolls: Set<UInt32>, buttons: Set<UInt32>)?
    private var claims: [UInt32: NodeView] = [:]
    private var tried = Set<UInt32>()
    private var pendingHideRoots: [NodeView] = []
    private var pendingClearLayers: [CoverageLayer] = []

    func notePendingClear(_ layer: CoverageLayer) {
        pendingClearLayers.append(layer)
    }

    func hideNewlyParked() {
        guard !pendingHideRoots.isEmpty else { return }
        let hide = {
            for root in self.pendingHideRoots where self.roots.contains(ObjectIdentifier(root)) {
                root.isHidden = true
            }
        }
        Presenter.withoutAnimation(hide)
        pendingHideRoots.removeAll(keepingCapacity: true)
    }

    func finishDeferredClears() {
        guard !pendingClearLayers.isEmpty else { return }
        for layer in pendingClearLayers where layer.needsDeferredClear {
            layer.clear()
        }
        pendingClearLayers.removeAll(keepingCapacity: true)
    }

    /// Batches applied inside a batch (`Presenter.applying`) neither park
    /// nor take: the outer batch's structure is not theirs.
    private var depth = 0

    func begin(_ batch: Batch) {
        depth += 1
        guard depth == 1 else { return }
        self.batch = batch; destroyed = nil; retiringLayers = nil; created = nil; claims.removeAll(); tried.removeAll()
    }
    func end() {
        depth -= 1
        guard depth == 0 else { return }
        // Every node of a claimed tree has a create op, so none is left; if
        // one were, it would be a hidden stray: it goes.
        for view in claims.values { view.forget(); view.removeFromSuperview() }
        hideNewlyParked()
        batch = nil; destroyed = nil; retiringLayers = nil; created = nil; claims.removeAll(); tried.removeAll()
        // A tree whose list left the window goes with it.
        for (shape, trees) in parked {
            if trees.allSatisfy({ $0.views[0]!.window != nil }) { continue }
            let kept = trees.filter { $0.views[0]!.window != nil }
            for tree in trees where tree.views[0]!.window == nil { drop(tree) }
            parked[shape] = kept.isEmpty ? nil : kept
        }
        // A reused view the batch gave no frame has a fresh view's.
        for view in unframed.values { if view.frame != .zero { presenter.moveOrPlace(view) { view.frame = .zero } }; view.grid = nil; view.hasPresenterFrame = false }
        unframed.removeAll()
    }
    /// Reused views, until the batch frames them.
    private var unframed: [UInt32: NodeView] = [:]
    func framed(_ id: UInt32) { if !unframed.isEmpty { unframed.removeValue(forKey: id) } }
    func isParked(_ view: UIView) -> Bool { !roots.isEmpty && roots.contains(ObjectIdentifier(view)) }
    func reset() {
        finishDeferredClears()
        pendingHideRoots.removeAll()
        for tree in parked.values.joined() { drop(tree) }
        unframed.removeAll()
        parked.removeAll()
    }
    /// A tree leaves the pool: its views are forgotten and its root leaves the list.
    private func drop(_ tree: Tree) {
        let root = tree.views[0]!
        roots.remove(ObjectIdentifier(root))
        parkedLayers.remove(ObjectIdentifier(root.layer))
        if tree.list != nil { innerCount -= 1 } else { count -= 1 }
        #if os(iOS)
        for case let view? in tree.views {
            presenter.menus.context.dropped(view)
            presenter.dragOut?.dropped(view)
            presenter.dragIn?.dropped(view)
        }
        #endif
        for view in tree.views { view?.forget() }
        root.removeFromSuperview()
    }
    /// Room for one more tree of `shape`: the least recently parked tree
    /// goes, of that shape when it is full, else of any shape.
    private func makeRoom(for shape: String) {
        var victim: (shape: String, index: Int)?
        if let trees = parked[shape], trees.filter({ $0.list == nil }).count >= Self.perShape {
            victim = trees.firstIndex { $0.list == nil }.map { (shape, $0) }
        } else if count >= Self.capacity {
            let oldest = parked.compactMap { key, trees in trees.first { $0.list == nil }.map { (key, $0) } }
                .min { $0.1.parked < $1.1.parked }
            victim = oldest.flatMap { key, tree in parked[key]?.firstIndex { $0.parked == tree.parked }.map { (key, $0) } }
        }
        guard let victim, var trees = parked[victim.shape] else { return }
        let tree = trees.remove(at: victim.index)
        parked[victim.shape] = trees.isEmpty ? nil : trees
        drop(tree)
        evictions += 1
    }

    /// The list `root` is a row of, when a collection owns it.
    private func list(holding root: UIView) -> NodeView? {
        guard let scroll = (root.superview as? ScrollContent)?.scroll, let list = scroll.superview as? NodeView,
              list.scroll === scroll, presenter.collections.owns(list.id) else { return nil }
        return list
    }
    /// Appends `view`'s shape into `out`, its views appended in preorder with a hole (nil) for
    /// each heavy leaf, which goes to `leaves`; false if it cannot park. Admits an untouched
    /// custom-menu overlay and records its invoker in `menuOverlays` for parking.
    private func appendShape(_ view: NodeView, into out: inout String, _ views: inout [NodeView?], _ leaves: inout [NodeView],
                             _ lists: inout [NodeView], _ menuOverlays: inout [NodeView]) -> Bool {
        // An inner list at rest parks with its row; its content is not part
        // of the row's shape (LLP 1068 §4.2.1).
        if Self.scrollers.contains(view.kind), view.scroll != nil, !view.swipeOwner {
            guard !lists.isEmpty || !views.isEmpty, atRest(view) else { return false }
            views.append(view); lists.append(view)
            out.append(view.kind); out.append("[]")
            return true
        }
        if Self.leaves.contains(view.kind) {
            let inside: UIView = view.overlay ?? view
            guard !inside.subviews.contains(where: { $0 is NodeView }) else { return false }
            if presenter.controls.parks(view) { views.append(view); out.append(Self.button); return true }
            views.append(nil); leaves.append(view)
            out.append(view.kind); out.append("*")
            return true
        }
        guard Self.kinds.contains(view.kind), view.scroll == nil, view.overlay == nil else { return false }
        #if os(iOS)
        guard !presenter.menus.isTouchedMenuInvoker(view) else { return false }
        let menuOverlay = presenter.menus.parkableOverlay(of: view)
        #else
        let menuOverlay: UIView? = nil
        #endif
        let container = view.container
        func own(_ sub: UIView) -> Bool {
            sub === view.symbolView || sub === view.materialView || sub === view.clipBox || sub === view.glassGroupView || sub === view.glassSlot
                || sub === view.textView || sub === view.boxExtension?.view
                || (menuOverlay != nil && sub === menuOverlay)
        }
        if container !== view {
            guard view.subviews.allSatisfy({ own($0) || ($0 === container) }) else { return false }
        }
        views.append(view)
        out.append(view.kind); out.append("(")
        for sub in container.subviews where !(container === view && own(sub)) && !(container === view.clipBox && (sub === view.textView || (view.isParagraph && sub === view.vibrancyView))) {
            guard let child = sub as? NodeView, appendShape(child, into: &out, &views, &leaves, &lists, &menuOverlays) else { return false }
        }
        if menuOverlay != nil { menuOverlays.append(view) }
        out.append(")")
        return true
    }
    /// An inner list that nothing moves: not under the reader's hand,
    /// decelerating or animating, not being corrected, no refresh running,
    /// unzoomed, no authored scroll pending (LLP 1068 §4.2.1).
    private func atRest(_ list: NodeView) -> Bool {
        guard let sv = list.scroll else { return false }
        #if os(tvOS)
        // tvOS has no refresh control.
        return !sv.scrollsItself && !presenter.collections.correcting
            && !presenter.collections.animating.contains(list.id)
            && !list.authoredScrollAnimating && !list.followingEndAnimated
            && presenter.elementScrolls.revealing(sv) == nil
            && sv.zoomScale == 1
            && list.pendingScrollTop == nil && list.pendingScrollLeft == nil
            && sv.layer.animationKeys()?.isEmpty ?? true
        #else
        return !sv.scrollsItself && !presenter.collections.correcting
            && !presenter.collections.animating.contains(list.id)
            && !list.authoredScrollAnimating && !list.followingEndAnimated
            && presenter.elementScrolls.revealing(sv) == nil
            && sv.refreshControl?.isRefreshing != true && sv.zoomScale == 1
            && list.pendingScrollTop == nil && list.pendingScrollLeft == nil
            && sv.layer.animationKeys()?.isEmpty ?? true
        #endif
    }
    private func destroyedIDs() -> Set<UInt32> {
        if let destroyed { return destroyed }
        var ids = Set<UInt32>()
        if let batch {
            for i in batch.ops.indices where batch.ops[i].op == .destroy { ids.insert(batch.ops[i].id) }
        }
        destroyed = ids
        return ids
    }

    private func retiringLayerIDs() -> Set<ObjectIdentifier> {
        if let retiringLayers { return retiringLayers }
        var ids = Set<ObjectIdentifier>()
        for id in destroyedIDs() {
            if let v = presenter.views[id],
               !presenter.modals.retainsRemovedView(v),
               !presenter.navigation.retainsRemovedView(v) {
                ids.insert(ObjectIdentifier(v.layer))
            }
        }
        retiringLayers = ids
        return ids
    }

    /// `root` is being destroyed: park its views and answer true, or answer
    /// false and leave the destroy to the caller. Nothing is destroyed or
    /// reset until the whole subtree has been found eligible.
    func retire(_ root: NodeView) -> Bool {
        guard depth == 1, !presenter.reorders.lifting, !presenter.swipeActions.assistive,
              !Self.leaves.contains(root.kind), list(holding: root) != nil,
              root.canvasAbove == nil, !presenter.modals.retainsRemovedView(root) else { return false }
        return park(root, under: nil)
    }
    /// Park `root`'s tree: a collection's row (`under` nil), or an inner
    /// list's card (LLP 1068 §4.2.1). False, and nothing touched, when any of
    /// it is ineligible.
    private func park(_ root: NodeView, under list: NodeView?) -> Bool {
        var views: [NodeView?] = [], leaves: [NodeView] = [], lists: [NodeView] = [], menuOverlays: [NodeView] = []
        var shape = ""
        shape.reserveCapacity(64)
        guard appendShape(root, into: &shape, &views, &leaves, &lists, &menuOverlays), list == nil || lists.isEmpty else { return false }
        let destroyed = destroyedIDs()
        guard views.allSatisfy({ $0.map { destroyed.contains($0.id) && recyclable($0) } ?? true }),
              leaves.allSatisfy({ destroyed.contains($0.id) && idle($0) && unhatched($0) }) else { return false }
        // The cards an inner list shows park under it before the list itself
        // is reset; the rest of its content goes by its own destroy ops.
        var cards: [(NodeView, NodeView)] = []
        for inner in lists {
            // A spacer (a box with no node children) is not a card.
            for case let card as NodeView in inner.scroll?.content?.subviews ?? []
                where destroyed.contains(card.id) && card.container.subviews.contains(where: { $0 is NodeView }) {
                cards.append((card, inner))
            }
        }
        // The heavy leaves go as any destroyed view goes (their arms run
        // unchanged), then the rest park.
        for leaf in leaves {
            leavesDropped[leaf.kind, default: 0] += 1
            let gone = presenter.release(leaf.id) { $0.forget() }
            gone?.removeFromSuperview()
        }
        if let list { makeRoom(under: list) } else { makeRoom(for: shape) }
        var images = ""
        var anyImage = false
        for case let view? in views where view.kind == "image" {
            if anyImage { images.append("|") }
            anyImage = true
            if let src = view.imageSource { images.append(src) }
        }
        let retiring = retiringLayerIDs()
        #if os(iOS)
        for view in menuOverlays { presenter.menus.parkOverlay(of: view) }
        #endif
        for case let view? in views {
            if view.kind == "control" { presenter.controls.park(view.id) }
            #if os(iOS)
            assert(!presenter.menus.context.isPreviewed(view), "a view handed to UIKit in a context preview must not park")
            #endif
            view.incarnation = 0
            #if os(iOS)
            presenter.menus.context.parked(view)
            presenter.dragOut?.parked(view)
            presenter.dragIn?.parked(view)
            #endif
            presenter.release(view.id, recycling: true) { $0.recycle() }
        }
        if depth > 0 {
            pendingHideRoots.append(root)
        } else {
            root.isHidden = true
        }
        // Past the rows, so the list's next children op moves none of them.
        // Skip `bringSubviewToFront` when every trailing sibling layer is already parked or retiring in this batch.
        if let host = root.superview {
            let layers = host.layer.sublayers ?? []
            var alreadyPastLive = false
            if let idx = layers.lastIndex(where: { $0 === root.layer }) {
                alreadyPastLive = true
                var j = idx + 1
                while j < layers.count {
                    let key = ObjectIdentifier(layers[j])
                    if !parkedLayers.contains(key) && !retiring.contains(key) {
                        alreadyPastLive = false
                        break
                    }
                    j += 1
                }
            }
            if !alreadyPastLive { host.bringSubviewToFront(root) }
        }
        generation += 1
        parked[shape, default: []].append(Tree(views: views, images: images, parked: generation, list: list.map(ObjectIdentifier.init)))
        roots.insert(ObjectIdentifier(root)); parkedLayers.insert(ObjectIdentifier(root.layer)); parks += 1
        if list != nil { innerCount += 1 } else { count += 1 }
        for (card, inner) in cards where parkedCards(under: inner) < Self.perList { _ = park(card, under: inner) }
        for inner in lists { inner.recycleScroll() }
        return true
    }
    private func parkedCards(under list: NodeView) -> Int {
        let key = ObjectIdentifier(list)
        return parked.values.joined().filter { $0.list == key }.count
    }
    /// Room for one more card under `list`: its least recently parked card
    /// goes when the list holds 12, the oldest card of any list at 96.
    private func makeRoom(under list: NodeView) {
        let key = ObjectIdentifier(list)
        let cards = parked.flatMap { shape, trees in trees.filter { $0.list != nil }.map { (shape, $0) } }
        let mine = cards.filter { $0.1.list == key }
        let victim = mine.count >= Self.perList ? mine.min { $0.1.parked < $1.1.parked }
            : innerCount >= Self.innerCapacity ? cards.min { $0.1.parked < $1.1.parked } : nil
        guard let (shape, tree) = victim, var trees = parked[shape],
              let index = trees.firstIndex(where: { $0.parked == tree.parked }) else { return }
        trees.remove(at: index)
        parked[shape] = trees.isEmpty ? nil : trees
        drop(tree)
        evictions += 1
    }
    /// Nothing about the view outlives its row's reset.
    private func recyclable(_ v: NodeView) -> Bool {
        presenter.views[v.id] === v && (v.scroll == nil || Self.scrollers.contains(v.kind)) && !v.scrollNeeded
            && v.field == nil && v.textArea == nil && v.video == nil && v.web == nil && v.metal == nil
            && v.overlay == nil && v.canvasInput == nil
            && idle(v)
            && v.swipeHold == nil && v.swipeHandoffTarget == nil && v.panSwipeHold == nil && v.heightHold == nil && v.reorderHold == nil && v.transformHold == nil && v.transformRecognizer == nil
            && !v.pressed && !v.hasPressContact && !presenter.isTouchedSource(v) && !presenter.fixedOverlay.isLifted(v) && !presenter.fixedOverlay.ownsHolder(for: v) && (v.gestureRecognizers ?? []).allSatisfy({ ($0 as? PointerRecognizer)?.idle == true || reportingPinchIdle($0) || contextual($0, of: v) || lookAtRest($0, of: v) || swipeAtRest($0, of: v) })
            && v.interactions.allSatisfy({ contextual($0, of: v) })
            && v.flowShapes.isEmpty && v.contextTransform.isIdentity
            && v.pendingScrollLeft == nil && v.pendingScrollTop == nil
            // A hatched node's view is the app's to keep (LLP 1075.003.000),
            // unless its hatch undoes what it adds (`reusable`, LLP
            // 1075.003.000.000 §8); the checks above still refuse a view
            // with interactions or gestures left on it. Its props and the mark
            // stay until it is forgotten, after its own destroy op.
            && unhatched(v)
    }
    private func reportingPinchIdle(_ recognizer: UIGestureRecognizer) -> Bool {
        #if os(iOS)
        return (recognizer as? ReportingPinch)?.idle == true || (recognizer as? ReportingIndirectPinch)?.idle == true
        #else
        return false
        #endif
    }
    /// A swipe or layout-pan recognizer at rest: it follows the node's handlers
    /// and props, so the next row's create ops keep or remove it cleanly.
    private func swipeAtRest(_ recognizer: UIGestureRecognizer, of v: NodeView) -> Bool {
        guard recognizer.state == .possible, recognizer.numberOfTouches == 0 else { return false }
        return recognizer === v.swipeRecognizer || recognizer === v.discreteSwipe || (recognizer === v.layoutPanRecognizer && v.layoutPanOrigin == nil)
    }
    /// A `:hover` look's recognizer with no pointer over it (LookHoverIOS.swift):
    /// it follows the style, which the next row's create ops set again
    /// (`rebind` drops the paint it shows).
    private func lookAtRest(_ recognizer: UIGestureRecognizer, of v: NodeView) -> Bool {
        #if os(iOS)
        guard recognizer === v.lookHoverRecognizer, recognizer.state == .possible else { return false }
        // (Not a hover held there: the hold's own recognizer goes with the hold.)
        return MainActor.assumeIsolated { !(HeldState.view === v && HeldState.state == "hover") }
        #else
        return false
        #endif
    }
    /// Not a hatched node, or one whose hatch undoes what it adds: a hatched
    /// heavy leaf is destroyed as any is, but its row stays out of the pool
    /// as the journal says (LLP 1075.003.000 §3.3).
    private func unhatched(_ v: NodeView) -> Bool { v.props["hatch"] == nil || v.hatchReusable }
    /// Not placed, focused, editing or about to be: a leaf so held keeps
    /// its row out of the pool, destroyed as before.
    /// A context menu's own (LLP 1021 §5.1): the node's long-press
    /// recognizer at rest, and its menu's interaction while no menu shows
    /// from it. They follow the node's handlers and props, so the next row's
    /// create ops and the menu host's sync set them again (`park` takes the
    /// interaction off first). A row whose menu is up is destroyed as before,
    /// and the menu ends as any unmounted source's does.
    private func contextual(_ recognizer: UIGestureRecognizer, of v: NodeView) -> Bool {
        // `.possible` holds while a touch is still being judged (a long press
        // waiting out its duration): at rest means no touch as well.
        guard recognizer.state == .possible, recognizer.numberOfTouches == 0 else { return false }
        #if os(iOS)
        if presenter.menus.context.owns(recognizer, on: v) || presenter.dragOut?.owns(recognizer, on: v) == true || presenter.dragIn?.owns(recognizer, on: v) == true { return true }
        #endif
        return recognizer === v.contextRecognizer
    }
    private func contextual(_ interaction: UIInteraction, of v: NodeView) -> Bool {
        #if os(iOS)
        return presenter.menus.context.owns(interaction, on: v) && presenter.menus.context.open?.source !== v
            || presenter.dragOut?.owns(interaction, on: v) == true
            || presenter.dragIn?.owns(interaction, on: v) == true
        #else
        return false
        #endif
    }
    private func idle(_ v: NodeView) -> Bool {
        #if os(iOS)
        if presenter.menus.context.isPreviewed(v) { return false }
        #endif
        return presenter.views[v.id] === v && v.placement == nil && !v.placementHidden && !v.focusVisible
            && !v.isFirstResponder && v.field?.isFirstResponder != true && v.textArea?.isFirstResponder != true
            && presenter.editing !== v && presenter.pendingFocusNode !== v
    }

    /// This batch's created nodes: kinds, children, parents, image sources,
    /// the lists that scroll and the native buttons.
    private func createdNodes() -> (kind: [UInt32: String], children: [UInt32: [UInt32]], parent: [UInt32: UInt32], image: [UInt32: String], scrolls: Set<UInt32>, buttons: Set<UInt32>)? {
        if let created { return created }
        guard let batch else { return nil }
        var kind: [UInt32: String] = [:], children: [UInt32: [UInt32]] = [:], parent: [UInt32: UInt32] = [:]
        var image: [UInt32: String] = [:], scrolls = Set<UInt32>(), buttons = Set<UInt32>()
        var flat = Set<UInt32>()
        for i in batch.ops.indices where batch.ops[i].op == .create {
            let id = batch.ops[i].id
            // A flat leaf is a layer, not a view: no part of a row's shape
            // (LLP 1068 §6.1), as a parked row's subviews do not hold it.
            if presenter.flats.batchFlat.contains(id) { flat.insert(id); continue }
            let opKind = batch.ops[i].kind
            kind[id] = opKind
            if opKind == "image" { image[id] = batch.ops[i].props["imageSource"] ?? "" }
            // A swipe row scrolls too, but it is a row's body, not a carousel.
            if Self.scrollers.contains(opKind), batch.ops[i].props["swipeContent"] == nil {
                let ox = batch.ops[i].style["overflow_x"]?.string
                let oy = batch.ops[i].style["overflow_y"]?.string
                if ox == "scroll" || ox == "auto" || oy == "scroll" || oy == "auto" { scrolls.insert(id) }
            }
            if opKind == "control", batch.ops[i].props["type"] == "button", batch.ops[i].style["appearance"]?.string != "none" { buttons.insert(id) }
        }
        for i in batch.ops.indices where batch.ops[i].op == .children {
            let opID = batch.ops[i].id
            let ids = flat.isEmpty ? batch.ops[i].ids : batch.ops[i].ids.filter { !flat.contains($0) }
            if kind[opID] != nil { children[opID] = ids }
            for child in ids where kind[child] != nil { parent[child] = opID }
        }
        created = (kind, children, parent, image, scrolls, buttons)
        return created
    }
    /// The collection list a node this batch creates will be a row of, and
    /// its row's root (LLP 1068 §5.1 asks which list a new leaf is in).
    func list(creating id: UInt32) -> NodeView? {
        guard depth >= 1, let c = createdNodes() else { return nil }
        var root = id
        while let up = c.parent[root], c.kind[up] != nil { root = up }
        guard let list = c.parent[root].flatMap({ presenter.views[$0] }), list.kind == "list",
              presenter.collections.owns(list.id) else { return nil }
        return list
    }

    /// A parked view for `id`, which this batch creates: the new subtree `id`
    /// belongs to claims a tree of its shape at its first create, if its
    /// parent is a collection's list and every node in it is new. A heavy
    /// leaf's id is a hole: nil, and the caller builds it.
    func take(_ id: UInt32) -> NodeView? {
        if let view = claims.removeValue(forKey: id) { return rebound(view, id) }
        guard depth == 1, count + innerCount > 0, batch != nil, let c = createdNodes() else { return nil }
        // An inner list, as `park` reads one: a collection's, or a scrolling
        // list or `scroll` this batch creates in a collection's row, which
        // parks as any live scroll view does, virtualized or not (a feed
        // post's carousel of every card). Taken only as a collection's, such
        // a row never matched its parked shape: it was built new, and its
        // parked trees were evicted unused.
        func inner(_ node: UInt32) -> Bool {
            c.kind[node] == "list" && presenter.collections.owns(node) || c.scrolls.contains(node) && list(creating: node) != nil
        }
        var root = id
        // An inner list's cards claim their own trees (LLP 1068 §4.2.1).
        while let up = c.parent[root], c.kind[up] != nil, !inner(up) { root = up }
        guard tried.insert(root).inserted, let up = c.parent[root], let list = presenter.views[up],
              list.kind == "list" && presenter.collections.owns(list.id) || inner(up),
              let kind = c.kind[root], !Self.leaves.contains(kind) else { return nil }
        var ids: [UInt32] = [], holes: [String] = []
        var key = ""
        key.reserveCapacity(64)
        func appendShape(_ node: UInt32) -> Bool {
            guard let kind = c.kind[node] else { return false }
            ids.append(node)
            if node != root, inner(node) { key.append(kind); key.append("[]"); return true }
            if Self.leaves.contains(kind) {
                guard c.children[node]?.isEmpty ?? true else { return false }
                if c.buttons.contains(node) { key.append(Self.button); return true }
                holes.append(kind)
                key.append(kind); key.append("*")
                return true
            }
            guard Self.kinds.contains(kind) else { return false }
            key.append(kind); key.append("(")
            if let children = c.children[node] {
                for child in children {
                    guard appendShape(child) else { return false }
                }
            }
            key.append(")")
            return true
        }
        guard appendShape(root), var trees = parked[key], !trees.isEmpty else { return nil }
        var images = ""
        if !c.image.isEmpty {
            var anyImage = false
            for nodeID in ids {
                if let src = c.image[nodeID] {
                    if anyImage { images.append("|") }
                    anyImage = true
                    images.append(src)
                }
            }
        }
        // A card prefers one parked under its own (reused) list view.
        var pick: Int?
        if innerCount > 0, let here = list.scroll?.content.map(ObjectIdentifier.init) {
            var firstMine: Int?
            for i in trees.indices where trees[i].list != nil && trees[i].views[0]!.superview.map(ObjectIdentifier.init) == here {
                if firstMine == nil { firstMine = i }
                if trees[i].images == images { pick = i; break }
            }
            if pick == nil { pick = firstMine }
        }
        let chosen = pick ?? trees.lastIndex { $0.images == images } ?? trees.count - 1
        let tree = trees.remove(at: chosen)
        parked[key] = trees.isEmpty ? nil : trees
        roots.remove(ObjectIdentifier(tree.views[0]!)); parkedLayers.remove(ObjectIdentifier(tree.views[0]!.layer)); takes += 1
        if tree.list != nil { innerCount -= 1 } else { count -= 1 }
        for kind in holes { leavesBuilt[kind, default: 0] += 1 }
        for (new, view) in zip(ids, tree.views) {
            guard let view else { continue }
            claims[new] = view; unframed[new] = view
        }
        return claims.removeValue(forKey: id).map { rebound($0, id) }
    }
    private func rebound(_ view: NodeView, _ id: UInt32) -> NodeView {
        view.rebind(id)
        #if os(iOS)
        presenter.menus.context.taken(view)
        #endif
        return view
    }

    /// What `layout agree` checks (LLP 1080.001 D2): each parked tree's root,
    /// which must stay hidden, and every view of every parked tree.
    var inspection: (roots: [NodeView], members: Set<ObjectIdentifier>) {
        var roots: [NodeView] = [], members = Set<ObjectIdentifier>()
        for tree in parked.values.joined() {
            if let root = tree.views.first ?? nil { roots.append(root) }
            for case let view? in tree.views { members.insert(ObjectIdentifier(view)) }
        }
        return (roots, members)
    }

    /// `state`'s pool section (LLP 1068 §6): what is parked, by shape
    /// count and in total, and the counters since launch.
    var observation: [String: Any] {
        ["parked": count, "shapes": parked.count, "capacity": Self.capacity, "perShape": Self.perShape,
         "parks": parks, "takes": takes, "evictions": evictions,
         "leavesDropped": leavesDropped, "leavesBuilt": leavesBuilt]
    }
}

extension NodeView {
    /// Parked (`NodePool`): what `forget` drops, except the view's presenter
    /// and its empty text hierarchy or symbol glyph view, which the next row reuses.
    func recycle() {
        resetScrollSnap()
        if hasLayoutHits { layoutHits = nil }
        actionSummary = nil
        ControlBars.left(self)
        trackClipboardHandlers(false)
        trackIntersections(listening: false)
        holdGone() // a held state goes with its node, parked under its row (HeldState.swift)
        cancelPressContact()
        retireActiveLayoutPan()
        handOffPointerContacts()
        pressContact = nil
        scrollEnd?.reset()
        #if os(iOS)
        extras?.reportingPinch?.resetForRecycle()
        extras?.reportingIndirectPinch?.resetForRecycle()
        if let scroll = scrollView { PinchLift.clear(for: scroll) }
        #endif
        extras?.textAX = nil
        if isParagraph { presenter?.forgetParagraph(self) }
        cancelSurfaceControls()
        if isParagraph || cachedTextLayout != nil || textRaster != nil { invalidateText() }
        cachedTextLayout = nil
        if columnRecord != nil {
            columnRecord = nil
            layoutColumnRules()
        }
        if let marker = proseMarker { marker.removeFromSuperlayer(); proseMarker = nil }
        if extras != nil { removeGroupedSeparator() }
        if textRasterLayer != nil || textBoxLayer != nil || textRaster != nil { parkTextRaster() }
        liveText = nil
        loadGeneration += 1
        if kind == "image" || imageSource != nil { presenter?.session?.rasters?.cancel(id) }
        // A symbol keeps its glyph and key: the same symbol again costs no
        // image, and `finishReuse` reports its size under the new id.
        buttonRasterView = nil
        if raster != nil { raster = nil }
        if let il = imageLayer {
            il.contents = nil
            il.sublayers?.forEach { $0.contents = nil }
        }
        imageSource = nil; hasPresenterFrame = false
        if !hasSymbol { image = nil }
        // Its effect is the last row's: the next row's starts afresh (LLP 1077 D12).
        if let leaf = symbolView { SymbolEffectState.of(leaf).endEffect(on: leaf) }
        symbolRefusal = nil
        inlinePressed = nil
        // The next node's hatch decides again.
        hatchReusable = false
        content = .zero
        fitContentHeight = nil
        // The next node's layout sends its own content box, if any
        kernelContentBox = nil; kernelPadding = nil
        needsCapture = false; paintedThisTurn = false
        // A parked view keeps no bitmap: its create ops paint it again.
        if layer.contents != nil { layer.contents = nil }
        if hasOwnBoxShadow { clearOwnBoxShadow() }
        drewFallbackText = false
        // Nor an extension, reach, or ancestor cover: the next node's is set for it (`setExtension`, `setReach`)
        if boxExtension != nil || extras?.extensionAsked != .zero { setExtension(.zero) }
        if let extras, extras.reach != .zero || extras.reachGiven || extras.cover != .zero || extras.laidOutOrigin != .zero || extras.appliedParentOrigin != .zero {
            let hadOutset = extras.reach != .zero || extras.cover != .zero || extras.laidOutOrigin != .zero || extras.appliedParentOrigin != .zero
            extras.reach = .zero
            extras.reachGiven = false
            extras.cover = .zero
            extras.laidOutOrigin = .zero
            extras.appliedParentOrigin = .zero
            if hadOutset, let place = grid { frame = place.drawn }
        }
        if bounds.origin != .zero { bounds.origin = .zero }
        if let extras {
            extras.swipeDownX = nil; extras.swipeArmed = false; extras.swipeOrigin = 0
            extras.swipeHandoffTarget = nil; extras.swipeHandoffX = 0
            extras.panSwipeTarget = nil; extras.panSwipeHold = nil; extras.panSwipeArmed = false
            extras.layoutPanOrigin = nil; extras.scrollTerms = nil; extras.scrollEventQueued = false
        }
        // Its material goes, whichever ask made it, its children back in the
        // node (LLP 1068 §4.1): the next row's props and style make a new one.
        if materialView != nil {
            props["backgroundMaterial"] = nil; props["defaultSurface"] = nil; style["backdrop_filter"] = nil
            updateMaterial()
        }
        // `glassGroupAuto` with it: a row recycled onto a numeric group must
        // not report the old one's `auto` (LLP 1053.000.000.000).
        if glassGroupView != nil { props["glassGroup"] = nil; props["glassGroupAuto"] = nil; syncGlassGroup() }
        // A parked view must not keep `NodeView.regionBars` above zero.
        if isRegionBar { style["safe_area_bar"] = nil }
        #if os(iOS)
        if portalRelay != nil { props["declaredParent"] = nil; syncPortalRelay() }
        #endif
    }
    /// An inner list parked with its row (LLP 1068 §4.2.1): back to a new
    /// list's scroll, with its delegate detached while it resets.
    func recycleScroll() {
        guard let sv = scroll else { return }
        afterScrollAnimation = nil
        if let e = extras { e.afterScrollToken &+= 1 }
        authoredScrollAnimating = false
        presenter?.pinnedRoom.forget(sv, node: self)
        resetScrollSnap()
        dropZoom()
        let delegate = sv.delegate
        sv.delegate = nil
        sv.resetForRecycle()
        presenter?.elementScrolls.forget(sv)
        sv.delegate = delegate
        content = .zero
        contentOrigin = .zero
        if let e = extras {
            e.beforeLayoutScroll = nil; e.hiddenScroll = nil; e.followedScroll = nil
            e.followsEndAfterInteraction = false; e.followingEndAnimated = false; e.authoredScrollUntil = 0
            e.anchoredScrollTop = nil; e.retainedScrollTop = nil; e.lastScrollEvent = []
            e.readingAnchors.removeAll(); e.activeReadingAnchor = nil; e.scrollAnchor = nil
            e.pendingScrollTop = nil; e.pendingScrollLeft = nil; e.pendingScrollTransfer = false
            e.heldSize = nil; e.toTopBegan = nil; e.scrollWritten = nil
            e.lastScrollAsk = 0
            e.scrollTerms = nil; e.keyboardInset = 0; e.scrollOrigin = 0
        }
    }
    /// Taken for `newID`: a fresh view's state, before its create ops, and
    /// a never-used incarnation (LLP 1068 §4.9). The create ops that install
    /// its props and handlers run in this batch, before any callback can.
    func rebind(_ newID: UInt32) {
        cancelPressContact()
        retireActiveLayoutPan()
        handOffPointerContacts()
        pressContact = nil
        hasRasterInterest = false
        paintExtras?.lastTintColor = nil
        id = newID
        incarnation = NodePool.issue()
        scrollEnd?.reset()
        afterScrollAnimation = nil
        authoredScrollAnimating = false
        if let e = extras { e.lastScrollAsk = 0 }
        #if os(iOS)
        extras?.reportingPinch?.resetForRecycle()
        extras?.reportingIndirectPinch?.resetForRecycle()
        if let scroll = scrollView { PinchLift.clear(for: scroll) }
        #endif
        focusedBySurfaceTouch = false
        if presenter?.pressHandoff?.control === self { presenter?.pressHandoff = nil } // another node's view now
        clearPropsForRebind()
        // UIKit's setters are not free, even to the same value.
        if extras?.disclosureHidden == true { disclosureHidden = false }
        if isHidden { isHidden = false }
        if presentedOpacity != 1 || alpha != 1 || boxFilter != nil { presentOpacity(1) }
        translatePx = .zero; translatePercent = .zero; layoutOffset = .zero; stickyOffset = .zero; zoomFactor = 1; zoomShift = .zero; layoutResize = .zero; endSurface(); scale = CGPoint(x: 1, y: 1); rotate = 0; if !isZeroRotationAxis { rotationAxis = Self.zeroAxis }; stopPressEase(); press = PressFeedback(); dropPressPaint()
        if !transform.isIdentity { transform = .identity }
        if !isUserInteractionEnabled { isUserInteractionEnabled = true }
        // With assistive technology's runtime loaded every accessibility
        // getter is UIKit's to answer, and costly. Only reset fields whose
        // dirty bit was set; keep `labelOrId` and `hidden` for `applyProps`.
        if a11yDirty != 0 {
            let deferElement = isParagraph || kind == "image"
            if !deferElement, (a11yDirty & A11yDirty.element) != 0, heldAccessibilityElement { isAccessibilityElement = false }
            if (a11yDirty & A11yDirty.traits) != 0 {
                if !isParagraph || (heldAccessibilityTraits != .staticText && !heldAccessibilityTraits.isEmpty) {
                    accessibilityTraits = []
                }
            }
            if (a11yDirty & A11yDirty.value) != 0, accessibilityValue != nil { accessibilityValue = nil }
            if (a11yDirty & A11yDirty.hint) != 0, accessibilityHint != nil { accessibilityHint = nil }
            if (a11yDirty & A11yDirty.modal) != 0, accessibilityViewIsModal { accessibilityViewIsModal = false }
            if (a11yDirty & A11yDirty.expanded) != 0, #available(iOS 18, tvOS 18, *), accessibilityExpandedStatus != .unsupported { accessibilityExpandedStatus = .unsupported }
            a11yDirty &= (A11yDirty.labelOrId | A11yDirty.hidden | (deferElement ? A11yDirty.element : 0) | (isParagraph ? A11yDirty.traits : 0))
        }
        if let parked = paintExtras?.parkedSvgScene {
            paintExtras?.parkedSvgScene = nil
            presenter?.svg?.rebind(parked, as: newID)
        }
        // The last node's summary of its actions (`childrenWithActions`), which the next one's actions make again
        actionSummary = nil
        if hasLayoutHits { layoutHits = nil }
        // The presenter's indexes for the new id (LLP 1068 §4.0): each is
        // filled by a property observer a rebind does not fire.
        if scroll != nil { presenter?.scrollers.insert(newID) }
        if materialView != nil { presenter?.materialNodes.insert(newID) }
        if !contextTransform.isIdentity { presenter?.contextNodes.insert(newID) }
    }
    /// After its create ops: a node that shows no symbol keeps no glyph
    /// view; one that shows the same symbol as before reports its size for
    /// its new id (a changed symbol already did).
    func finishReuse() {
        guard kind == "image" else { return }
        if imageSource?.hasPrefix("symbol:") != true { clearSymbol(); image = nil; return }
        if hasSymbol { presenter?.queueIntrinsicSize(self, generation: loadGeneration, image?.size) }
    }
}
#endif
