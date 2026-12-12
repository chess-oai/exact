// @ref LLP 1127 D17, D5; LLP 1084.000 D3, D4 — an expanded split's empty detail
// placeholder box and semantic row disclosure hiding on iOS.
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

/// The detail controller UIKit holds while a split stack is at its root (LLP 1127 D17):
/// keeps N1's bar (and with it UIKit's sidebar button), and mounts the root route's
/// `navigationSplit="placeholder"` box when one is authored and the split is expanded.
final class SplitPlaceholderController: UIViewController {
    private weak var hostRef: NavigationHost?
    var host: NavigationHost? {
        get { hostRef?.livePresenter != nil ? hostRef : nil }
        set { hostRef = newValue }
    }
    weak var split: SplitIOS?
    private(set) weak var owner: RouteController?
    private(set) weak var root: NodeView?
    private let mount = PresentationMount()
    /// A batch touched the mounted placeholder's style or frame: ask the runner to
    /// show it again so authored `display: none` or margin updates cannot hide it.
    var restyled = false

    override func viewDidLoad() {
        super.viewDidLoad()
        #if os(iOS)
        view.backgroundColor = .systemBackground
        #endif
        mount.frame = view.bounds
        mount.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(mount)
        #if os(iOS)
        if let presenter = host?.presenter { mount.relay = MountRelay(presenter, mount: mount) }
        #endif
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        if mount.frame != view.bounds { mount.frame = view.bounds }
        if root != nil { host?.presenter.owners.publish() }
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if root != nil { host?.presenter.owners.publish() }
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if root != nil { host?.presenter.owners.publish() }
    }

    /// Whether the placeholder box is currently displayed in an expanded split's detail pane.
    var shown: Bool {
        guard let root, let host, host.presenter.views[root.id] === root,
              let split, !split.controller.isCollapsed, split.detail.topViewController === self,
              let view = viewIfLoaded, view.window != nil, !view.bounds.isEmpty else { return false }
        return true
    }

    /// Mount `next` (from `nextOwner`) in the empty detail pane, or with nil return any
    /// mounted placeholder back to its owning root route.
    func bind(_ next: NodeView?, owner nextOwner: RouteController?) {
        guard let host else {
            if let previous = root {
                root = nil
                owner = nil
                previous.removeFromSuperview()
            }
            return
        }
        if root === next && owner === nextOwner {
            if let next, next.superview !== mount {
                loadViewIfNeeded()
                #if os(iOS)
                if mount.relay == nil { mount.relay = MountRelay(host.presenter, mount: mount) }
                #endif
                mount.addSubview(next)
                host.presenter.regrid(next)
            }
            return
        }
        let previous = root
        let previousOwner = owner
        root = next
        owner = next != nil ? nextOwner : nil
        restyled = false
        if let previous {
            if host.presenter.views[previous.id] === previous, let parent = previousOwner?.node.container {
                if previous.superview !== parent { parent.addSubview(previous) }
                host.presenter.regrid(previous)
            } else {
                previous.removeFromSuperview()
            }
        }
        if let next {
            loadViewIfNeeded()
            #if os(iOS)
            if mount.relay == nil { mount.relay = MountRelay(host.presenter, mount: mount) }
            #endif
            if next.superview !== mount { mount.addSubview(next) }
            host.presenter.regrid(next)
        }
        host.presenter.owners.publish()
    }

    func releasePlaceholder() {
        bind(nil, owner: nil)
    }
}

extension NavigationHost {
    /// Bind or release `columns.empty`'s placeholder box according to whether the split is
    /// expanded and showing its empty detail controller (LLP 1127 D17).
    func syncSplitPlaceholder(_ columns: SplitIOS) {
        let rootRoute = columns.list.stackRoutes.first as? RouteController
        let midRoute = columns.supplementaryRoutes.first
        let wants = !ExactEnv.authoredChrome
            && !columns.controller.isCollapsed
            && columns.detail.topViewController === columns.empty
        guard wants else {
            columns.empty.releasePlaceholder()
            return
        }
        if let midRoute, let box = splitPlaceholderNode(of: midRoute, rulePlaceholder: columns.rule?.middleSplit?.placeholder, in: columns) {
            columns.empty.bind(box, owner: midRoute)
            return
        }
        guard let rootRoute, let box = splitPlaceholderNode(of: rootRoute, rulePlaceholder: columns.rule?.placeholder, in: columns) else {
            columns.empty.releasePlaceholder()
            return
        }
        columns.empty.bind(box, owner: rootRoute)
    }

    private func splitPlaceholderNode(of owner: RouteController, rulePlaceholder: UInt32?, in columns: SplitIOS) -> NodeView? {
        if let id = rulePlaceholder, let node = presenter.views[id],
           node.props["navigationSplit"] == "placeholder" {
            return node
        }
        if let mounted = columns.empty.root, columns.empty.owner === owner,
           presenter.views[mounted.id] === mounted, mounted.props["navigationSplit"] == "placeholder" {
            return mounted
        }
        for id in presenter.chrome.ids("navigationSplit:placeholder") {
            guard let node = presenter.views[id], node.superview === owner.node.container else { continue }
            return node
        }
        return nil
    }

    /// Note batches that restyle or move any mounted split placeholder so the runner keeps
    /// its shown style (`Runner::show_split_placeholder`).
    func notePlaceholderBatch(_ batch: Batch) {
        var needsPublish = false
        for columns in allSplits {
            guard let id = columns.empty.root?.id else { continue }
            if batch.ops.contains(where: { $0.id == id && ($0.op == .style || $0.op == .frame) }) {
                columns.empty.restyled = true
                needsPublish = true
            }
        }
        if needsPublish { presenter.owners.publish() }
    }

    func placeholderOwns(_ node: NodeView, under parent: NodeView) -> Bool {
        allSplits.contains { $0.empty.root === node && $0.empty.owner?.node === parent }
    }

    func splitPlaceholderParent(of view: UIView) -> NodeView? {
        allSplits.first(where: { $0.empty.root === view })?.empty.owner?.node
    }

    var splitPlaceholders: [(root: NodeView, controller: UIViewController, view: UIView, shown: Bool, restyled: Bool)] {
        allSplits.compactMap { columns in
            guard let root = columns.empty.root, presenter.views[root.id] === root,
                  let view = columns.empty.viewIfLoaded else { return nil }
            return (root, columns.empty, view, columns.empty.shown, columns.empty.restyled)
        }
    }

    func clearPlaceholderRestyled() -> [UInt32] {
        var cleared: [UInt32] = []
        for columns in allSplits where columns.empty.restyled {
            columns.empty.restyled = false
            if let id = columns.empty.root?.id { cleared.append(id) }
        }
        return cleared
    }

    func restorePlaceholderRestyled(_ ids: [UInt32]) {
        guard !ids.isEmpty else { return }
        let set = Set(ids)
        for columns in allSplits where columns.empty.root.map({ set.contains($0.id) }) == true {
            columns.empty.restyled = true
        }
    }

    func placeholderRouteKey(containing view: UIView) -> String? {
        for columns in allSplits {
            if let root = columns.empty.root, view === root || view.isDescendant(of: root) {
                return columns.empty.owner?.key
            }
        }
        return nil
    }

    /// Whether `view` lies inside a mounted split placeholder and is inactive there (LLP 1127 D5):
    /// live when the empty detail is exposed, inert under an overlaid sidebar or a modal.
    func placeholderInactive(containing view: UIView) -> Bool? {
        for columns in allSplits {
            guard let root = columns.empty.root, view === root || view.isDescendant(of: root) else { continue }
            guard columns.empty.shown else { return true }
            if columns !== split { return true }
            if !presenter.modalHost.routes.isEmpty { return true }
            return columns.overlaysDetail
        }
        return nil
    }

    /// Visibility claim for the active split's mounted placeholder, when shown (LLP 1127 D5).
    func placeholderShownClaim() -> (UInt32, BlockShown)? {
        guard let split, split.empty.shown, let id = split.empty.root?.id else { return nil }
        let over = presenter.modalHost.routes
        if !over.isEmpty {
            return (id, over.allSatisfy { NavigationRules.sheetLike($0.kind) } ? .under : .hidden)
        }
        return (id, split.overlaysDetail ? .under : .beside)
    }

    /// Hides semantic row disclosures (`rowDisclosure == "semantic"`) in every list of an
    /// expanded split's primary root route, and restores them when collapsed or outside a
    /// sidebar (LLP 1084.000 D3, D4). Returns the set of hidden node IDs and whether it changed.
    @discardableResult
    func syncRowDisclosures() -> (ids: Set<UInt32>, changed: Bool) {
        var wanted: Set<UInt32> = []
        #if os(iOS)
        if !ExactEnv.authoredChrome, allSplits.contains(where: { $0.settlesExpanded }) {
            for node in presenter.carrying("rowDisclosure") where node.props["rowDisclosure"] == "semantic" {
                if keepsSelection(node) { wanted.insert(node.id) }
            }
        }
        #endif
        for id in hiddenDisclosures where !wanted.contains(id) {
            presenter.views[id]?.disclosureHidden = false
        }
        for id in wanted {
            presenter.views[id]?.disclosureHidden = true
        }
        let changed = wanted != hiddenDisclosures
        hiddenDisclosures = wanted
        return (wanted, changed)
    }

    func releaseHiddenDisclosures() {
        for id in hiddenDisclosures { presenter.views[id]?.disclosureHidden = false }
        hiddenDisclosures.removeAll()
    }
}
#endif
