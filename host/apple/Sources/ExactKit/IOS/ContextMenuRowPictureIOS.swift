#if os(iOS)
import UIKit

extension ContextMenuHost {
    /// The preview's root view: notifies the presenter once UIKit moves it into
    /// the preview window so deferred text rasters publish before the preview shows.
    final class PreviewView: UIView {
        weak var presenter: Presenter?
        override func didMoveToWindow() {
            super.didMoveToWindow()
            guard window != nil else { return }
            presenter?.paintVisibleText()
            presenter?.requestTextPublication()
        }
    }

    /// The preview's controller: its view holds the lifted row.
    final class PreviewController: UIViewController {
        weak var presenter: Presenter? {
            didSet { (viewIfLoaded as? PreviewView)?.presenter = presenter }
        }
        var onDeinit: (() -> Void)?
        convenience init(presenter: Presenter?) {
            self.init(nibName: nil, bundle: nil)
            self.presenter = presenter
        }
        deinit {
            guard let onDeinit else { return }
            if Thread.isMainThread { onDeinit() } else { DispatchQueue.main.async(execute: onDeinit) }
        }
        override func loadView() {
            let root = PreviewView()
            root.presenter = presenter
            view = root
        }
        override func viewWillAppear(_ animated: Bool) {
            super.viewWillAppear(animated)
            publishText()
        }
        override func viewDidLayoutSubviews() {
            super.viewDidLayoutSubviews()
            publishText()
        }
        func publishText() {
            guard viewIfLoaded?.window != nil else { return }
            presenter?.paintVisibleText()
            presenter?.requestTextPublication()
        }
    }

    /// The live preview controller's view while UIKit is showing a lifted `contextPreview` row.
    var previewSurface: UIView? {
        guard open?.preview != nil, let view = open?.controller?.viewIfLoaded, view.window != nil else { return nil }
        return view
    }

    /// Marks every live `NodeView` UIKit retains for this preview callback (the returned
    /// preview's view, target container, and any `LiftStage` parent, or `interaction.view`
    /// and its parent node when nil falls back to UIKit's default preview) ineligible for
    /// reuse from this moment, whatever `hidePopover` clears later.
    @discardableResult
    func notePreview(_ preview: UITargetedPreview?, interaction: UIContextMenuInteraction) -> UITargetedPreview? {
        if let preview {
            recordPreviewed(preview.view)
            recordPreviewed(preview.target.container)
            if let stage = preview.target.container as? LiftStage { recordPreviewed(stage.parent) }
        } else if let view = interaction.view, view.window != nil {
            recordPreviewedWithParent(view)
        }
        return preview
    }

    /// Marks the interaction view, source, touched view, and their immediate parent nodes
    /// ineligible for reuse when an active `UIContextMenuConfiguration` is abandoned before
    /// UIKit finishes `willEndFor`, so a late highlight or dismissal callback cannot fall
    /// back to a reused view or target container.
    func protectAbandoned(_ owner: Open) {
        guard owner.interaction != nil else { return }
        recordPreviewedWithParent(owner.interaction?.view)
        recordPreviewedWithParent(owner.source)
        recordPreviewedWithParent(owner.touched)
    }

    private func recordPreviewed(_ view: UIView?) {
        if let view, let node = NodeView.innermost(view), node.incarnation != 0 { previewedViews.add(node) }
    }

    private func recordPreviewedWithParent(_ view: UIView?) {
        guard let view, let node = NodeView.innermost(view), node.incarnation != 0 else { return }
        previewedViews.add(node)
        recordPreviewed(node.superview)
    }

    func isPreviewed(_ node: NodeView) -> Bool {
        previewedViews.anyObject != nil && previewedViews.contains(node)
    }

    private final class AssociatedRelease {
        private let onDeinit: () -> Void
        init(_ onDeinit: @escaping () -> Void) { self.onDeinit = onDeinit }
        deinit {
            let call = onDeinit
            if Thread.isMainThread { call() } else { DispatchQueue.main.async(execute: call) }
        }
    }

    private static var configurationReleaseKey: UInt8 = 0

    /// Observes when UIKit drops `configuration` without delivering `willEndFor`.
    func trackConfiguration(_ configuration: UIContextMenuConfiguration, for owner: Open) {
        let sentinel = AssociatedRelease { [weak self, weak owner] in
            guard let self, let owner else { return }
            self.reapAbandoned(owner)
        }
        objc_setAssociatedObject(configuration, &Self.configurationReleaseKey, sentinel, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }

    /// True once UIKit has dropped both the unshown configuration and any preview controller.
    func isOwnerAbandoned(_ owner: Open) -> Bool {
        owner.interaction != nil && !owner.shown && !owner.committed
            && owner.keyboardConfiguration == nil
            && owner.configuration == nil && owner.controller == nil
    }

    /// Reclaims `owner` after UIKit abandons both its unshown configuration and preview controller,
    /// without disturbing any unrelated live presentation's `KeptMenu` state.
    func reapAbandoned(_ owner: Open) {
        guard open === owner, isOwnerAbandoned(owner) else { return }
        open = nil
        let hadArtifacts = owner.toggled || owner.preview != nil || owner.runPreview != nil || owner.hiddenRun != nil
        restore(owner, markSyncOwed: hadArtifacts)
    }

    func install(_ interaction: UIContextMenuInteraction, on view: UIView) {
        let before = companions(of: view)
        view.addInteraction(interaction)
        let added = companions(of: view).subtracting(before).subtracting([ObjectIdentifier(interaction)])
        recognizers[ObjectIdentifier(interaction)] = Attached(view: view, companions: added)
    }

    /// One of ours off its view, with the interactions UIKit added beside it:
    /// it leaves one of them (a click-presentation feedback generator) on
    /// the view when only the menu's is removed (measured), which would keep
    /// the view out of the node pool for good. Retaining a weak reference to
    /// the view cleans up those companions even if `interaction.view` is already nil.
    func detach(_ interaction: UIContextMenuInteraction) {
        let attached = recognizers.removeValue(forKey: ObjectIdentifier(interaction))
        let added = attached?.companions ?? []
        (interaction as? NodeMenuInteraction)?.kept = nil // The host already accounts for this removal.
        if let view = interaction.view { view.removeInteraction(interaction) }
        if let view = interaction.view ?? attached?.view {
            for other in view.interactions where added.contains(ObjectIdentifier(other)) { view.removeInteraction(other) }
        }
        // UIKit may skip the dismissal callback for an interaction it no longer holds
        if let owner = focusOwner, owner.interaction === interaction { restoreFocus(for: owner.configuration) }
    }

    /// A mount takes an interaction while one of `sources` is a logical
    /// ancestor of its route, and gives it back when none is: a sheet's,
    /// and the tab bar's accessory, whose element stands for the route.
    func syncMounts(_ presenter: Presenter, sources: [NodeView]) {
        let mounts = presenter.modals.mounted.map { ($0.mount as any RelayMount, $0.route) } + presenter.navigation.relayMounts.map { ($0.mount, $0.node) }
        syncMountList(mounts, presenter: presenter, sources: sources)
    }

    func syncMountList(_ mounts: [(any RelayMount, NodeView)], presenter: Presenter, sources: [NodeView]) {
        var live: Set<ObjectIdentifier> = []
        for (mount, route) in mounts {
            guard sources.contains(where: { $0 !== route && presenter.logicallyWithin(route, $0) }) else { continue }
            let key = ObjectIdentifier(mount)
            live.insert(key)
            if let existing = mountInteractions[key], existing.view !== mount {
                if open?.interaction === existing, let owner = open {
                    restore(owner)
                    open = nil
                }
                existing.dismissMenu()
                detach(existing)
                mountInteractions[key] = nil
            }
            if mountInteractions[key] == nil {
                let interaction = NodeMenuInteraction(delegate: self)
                interaction.kept = menus?.kept
                install(interaction, on: mount)
                mountInteractions[key] = interaction
            }
        }
        for (key, interaction) in mountInteractions where !live.contains(key) {
            if open?.interaction === interaction, let owner = open {
                restore(owner)
                open = nil
            }
            interaction.dismissMenu()
            detach(interaction)
            mountInteractions[key] = nil
        }
    }

    /// `row` as the screen shows it now, in its own box, without its disclosure chevron (LLP 1084.000), which says where
    /// the row leads and is no part of what it shows; nil where it draws nothing yet
    static func picture(of row: NodeView, in presenter: Presenter?) -> UIImage? {
        guard row.bounds.width > 0, row.bounds.height > 0 else { return nil }
        let chevrons = presenter?.views.values.filter { $0.props["rowDisclosure"] != nil && $0.isDescendant(of: row) } ?? []
        var drawn = false
        let picture = UIGraphicsImageRenderer(bounds: row.bounds).image { context in
            drawn = row.drawHierarchy(in: row.bounds, afterScreenUpdates: false)
            for chevron in chevrons { context.cgContext.clear(chevron.convert(chevron.bounds, to: row)) }
        }
        return drawn ? picture : nil
    }

    /// A painted list's row's menu preview: its picture on the cell's ground, fitted to the platter UIKit gives it
    static func preview(showing picture: UIImage) -> UIViewController {
        let controller = PreviewController()
        let image = UIImageView(image: picture)
        image.frame = controller.view.bounds
        image.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        image.contentMode = .scaleAspectFit
        controller.view.backgroundColor = .systemBackground
        controller.view.addSubview(image)
        controller.preferredContentSize = picture.size
        return controller
    }
}

extension MenuHost {
    /// Whether UIKit shows a context menu from `node`'s view now (LLP 1094.000 D4).
    package func showsContextMenu(of node: NodeView) -> Bool { context.shows(node) }
}
#endif
