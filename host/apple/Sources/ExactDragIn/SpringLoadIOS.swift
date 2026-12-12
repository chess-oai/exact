// @ref LLP 1094.002 D5 — UIKit's spring loading (`UISpringLoadedInteraction`, with no timer
// of ours) on a `NodeView` outside grouped lists and bars that declares `springload="true"`.
// A grouped-list row's interaction is its `GroupedCell`'s (`GroupedSpringLoadIOS.swift`), a
// header bar item's is in `NavigationBarIOS.swift` and `BarHostedIOS.swift`, and a native tab
// sets `UITab.isSpringLoaded` or `UITabBarItem.isSpringLoaded` (`TabsIOS.swift`).
#if os(iOS)
import ExactKit
import UIKit

/// The spring-loading effect of a node that hears `dragenter` or `dragover`: none, as the app paints the node's hover
/// from them; UIKit's default effect would darken the node's whole view over that hover (LLP 1094.002 D5)
final class OwnHoverSpringLoadEffect: NSObject, UISpringLoadedInteractionEffect {
    static let shared = OwnHoverSpringLoadEffect()
    func interaction(_ interaction: UISpringLoadedInteraction, didChangeWith context: UISpringLoadedInteractionContext) {}
}

final class SpringLoadIOS: NSObject, UISpringLoadedInteractionBehavior {
    private weak var presenter: Presenter?
    private weak var target: DropTarget?
    private var interactions: [UInt32: UISpringLoadedInteraction] = [:]
    private var owners: [ObjectIdentifier: (id: UInt32, incarnation: UInt64)] = [:]
    private var companions: [ObjectIdentifier: Set<ObjectIdentifier>] = [:]
    private let parkedViews = NSHashTable<NodeView>.weakObjects()

    init(_ presenter: Presenter, target: DropTarget) {
        self.presenter = presenter
        self.target = target
        super.init()
    }

    func sync() {
        guard let presenter else { return }
        let springIDs = presenter.chrome.ids("springload")
        if springIDs.isEmpty && interactions.isEmpty && parkedViews.count == 0 { return }
        var wanted: [UInt32: NodeView] = [:]
        for id in springIDs {
            guard let v = presenter.views[id], v.props["springload"] == "true" else { continue }
            if Self.ownedByProjection(v, in: presenter) { continue }
            wanted[id] = v
        }

        for (id, interaction) in interactions where wanted[id] == nil || interaction.view !== wanted[id] {
            if let view = interaction.view { detach(interaction, from: view) }
            else {
                companions[ObjectIdentifier(interaction)] = nil
                owners[ObjectIdentifier(interaction)] = nil
            }
            interactions[id] = nil
        }

        for v in parkedViews.allObjects where presenter.views[v.id] === v {
            parkedViews.remove(v)
            if wanted[v.id] !== v { ours(v).forEach { detach($0, from: v) } }
        }

        for (id, v) in wanted {
            // Make the interaction again for another incarnation, or for a node that took up or gave up painting its hover
            let paintsHover = Self.paintsHover(v)
            if let existing = interactions[id], let bound = owners[ObjectIdentifier(existing)],
               bound.incarnation != v.incarnation || Self.quiet(existing) != paintsHover {
                if let view = existing.view { detach(existing, from: view) }
                interactions[id] = nil
            }
            let interaction = interactions[id] ?? ours(v).first ?? attach(to: v)
            interactions[id] = interaction
            owners[ObjectIdentifier(interaction)] = (id, v.incarnation)
        }
    }

    func reset() {
        for (_, interaction) in interactions {
            if let view = interaction.view { detach(interaction, from: view) }
        }
        interactions.removeAll()
        owners.removeAll()
        companions.removeAll()
        parkedViews.removeAllObjects()
    }

    func owns(_ interaction: UIInteraction, on view: UIView) -> Bool {
        if let spring = interaction as? UISpringLoadedInteraction, owners[ObjectIdentifier(spring)] != nil { return true }
        return came(ObjectIdentifier(interaction), on: view)
    }

    func owns(_ recognizer: UIGestureRecognizer, on view: UIView) -> Bool {
        came(ObjectIdentifier(recognizer), on: view)
    }

    func parked(_ view: NodeView) {
        interactions = interactions.filter { $0.value.view !== view }
        // Take the interaction off so that a recycled view carries none of its last node's (LLP 1094.002 D5)
        ours(view).forEach { detach($0, from: view) }
        parkedViews.remove(view)
    }

    func dropped(_ view: NodeView) {
        parkedViews.remove(view)
        ours(view).forEach { detach($0, from: view) }
    }

    /// Whether `node`'s spring loading is another owner's, or no one's, so that each
    /// node carries one interaction at most (LLP 1094.002 D5): a row a grouped list
    /// draws or carries has its `GroupedCell`'s, a hosted bar item (under a
    /// `HoldsBarReadout`) its `HostedItemView`'s, and a node under a hidden view
    /// none. A node nested in a carried custom row is not the row, so it keeps its
    /// own interaction here.
    private static func ownedByProjection(_ node: NodeView, in presenter: Presenter) -> Bool {
        if presenter.groupedLists?.draws(node.id) == true { return true }
        if presenter.groupedLists?.carrier(of: node) != nil { return true }
        if node.superview is HoldsBarReadout { return true }
        if sequence(first: node as UIView, next: \.superview).contains(where: { $0.isHidden }) { return true }
        return false
    }

    private func ours(_ view: UIView) -> [UISpringLoadedInteraction] {
        view.interactions.compactMap { $0 as? UISpringLoadedInteraction }.filter { owners[ObjectIdentifier($0)] != nil }
    }

    private static func quiet(_ interaction: UISpringLoadedInteraction) -> Bool { interaction.interactionEffect is OwnHoverSpringLoadEffect }
    private static func paintsHover(_ node: NodeView) -> Bool { node.handlers.contains("dragenter") || node.handlers.contains("dragover") }

    private func attach(to view: NodeView) -> UISpringLoadedInteraction {
        let effect = Self.paintsHover(view) ? OwnHoverSpringLoadEffect.shared : nil
        let interaction = UISpringLoadedInteraction(interactionBehavior: self, interactionEffect: effect) { [weak self] interaction, context in
            self?.activate(interaction, context: context)
        }
        let before = Self.companions(of: view)
        view.addInteraction(interaction)
        companions[ObjectIdentifier(interaction)] = Self.companions(of: view).subtracting(before).subtracting([ObjectIdentifier(interaction)])
        owners[ObjectIdentifier(interaction)] = (view.id, view.incarnation)
        return interaction
    }

    private func detach(_ interaction: UISpringLoadedInteraction, from view: UIView) {
        let key = ObjectIdentifier(interaction)
        owners[key] = nil
        let added = companions.removeValue(forKey: key) ?? []
        view.removeInteraction(interaction)
        for other in view.interactions where added.contains(ObjectIdentifier(other)) { view.removeInteraction(other) }
        for other in view.gestureRecognizers ?? [] where added.contains(ObjectIdentifier(other)) { view.removeGestureRecognizer(other) }
    }

    private func came(_ id: ObjectIdentifier, on view: UIView) -> Bool {
        ours(view).contains { companions[ObjectIdentifier($0)]?.contains(id) == true }
    }

    private static func companions(of view: UIView) -> Set<ObjectIdentifier> {
        Set((view.gestureRecognizers ?? []).map(ObjectIdentifier.init) + view.interactions.map(ObjectIdentifier.init))
    }

    // MARK: Eligibility and activation

    private func eligibleNode(for interaction: UISpringLoadedInteraction, at windowPoint: CGPoint? = nil) -> NodeView? {
        guard let presenter, let bound = owners[ObjectIdentifier(interaction)],
              let node = presenter.views[bound.id],
              interaction.view === node,
              node.incarnation == bound.incarnation,
              node.props["springload"] == "true",
              !node.disabled, !node.formDisabled, !node.inert else { return nil }
        if let windowPoint {
            guard target?.canSpringLoad(node, at: windowPoint) == true else { return nil }
        } else if node.handlers.contains("drop"), target?.acceptsActiveDrag(on: node) != true {
            return nil
        }
        return node
    }

    func shouldAllow(_ interaction: UISpringLoadedInteraction, with context: UISpringLoadedInteractionContext) -> Bool {
        guard let window = interaction.view?.window else { return false }
        let point = context.location(in: window)
        guard eligibleNode(for: interaction, at: point) != nil else { return false }
        return true
    }

    func activate(_ interaction: UISpringLoadedInteraction, context: UISpringLoadedInteractionContext) {
        guard let presenter, let view = interaction.view, let window = view.window else { return }
        let point = context.location(in: window)
        guard let node = eligibleNode(for: interaction, at: point) else { return }
        ExactSession.personAct(at: node) {
            presenter.press(node.id)
        }
    }
}
#endif
