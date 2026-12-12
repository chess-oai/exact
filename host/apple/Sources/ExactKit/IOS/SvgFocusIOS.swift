// iOS and tvOS SVG shape focus responder, Tab traversal integration,
// focus(id)/blur(id), keyboard/remote activation, and per-shape
// UIAccessibilityElement support (LLP 1055.000 D17). Public UIKit APIs only.
#if os(iOS) || os(tvOS)
import UIKit

/// One focus stop in sequential Tab traversal on iOS/tvOS.
enum FocusStop {
    case node(NodeView)
    case svg(NodeView, SvgKeyView)

    var tabOrder: Int {
        switch self {
        case .node(let n): return n.tabOrder
        case .svg(_, let s): return s.tabOrder
        }
    }

    var isFocused: Bool {
        switch self {
        case .node(let n):
            return n.isFirstResponder || n.projectedReorderResponder()?.isFirstResponder == true
                || n.field?.isFirstResponder == true || n.textArea?.isFirstResponder == true
        case .svg(_, let s):
            return s.isFirstResponder
        }
    }
}

/// Lightweight UIKit responder standing for one rendered interactive SVG
/// element inside an `svg` `NodeView`.
package final class SvgKeyView: UIView {
    weak var owner: NodeView?
    package let id: UInt32
    var item: SvgInteractiveItem? { owner?.presenter?.svgFocusItem(id)?.item }
    var tabOrder: Int { item?.tabOrder ?? 0 }

    init(owner: NodeView, id: UInt32) {
        self.owner = owner
        self.id = id
        super.init(frame: .zero)
        backgroundColor = .clear
        isOpaque = false
        isAccessibilityElement = false
        accessibilityElementsHidden = true
    }

    required init?(coder: NSCoder) { nil }
    package override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? { nil }

    package override var canBecomeFirstResponder: Bool {
        guard let owner, let item,
              !owner.formDisabled, !owner.inert, !owner.cssVisibilityHidden, !owner.isHidden,
              item.focusable,
              owner.presenter?.svgItemBounds(owner: owner, node: id) != nil else { return false }
        return true
    }

    #if os(iOS)
    private static let noKeyboard = UIView(frame: .zero)
    package override var inputView: UIView? { isFirstResponder ? Self.noKeyboard : nil }
    #endif

    package override var keyCommands: [UIKeyCommand]? { (super.keyCommands ?? []) + NodeView.tabCommands }
    @objc func focusNextNode() { owner?.presenter?.moveFocus(backward: false) }
    @objc func focusPreviousNode() { owner?.presenter?.moveFocus(backward: true) }

    package override func becomeFirstResponder() -> Bool {
        guard canBecomeFirstResponder, super.becomeFirstResponder() else { return false }
        if let owner {
            owner.presenter?.collections.pinsChanged()
            owner.inputCanvas?.canvasInput?.focused()
            if owner.presenter?.menus.focus.quiet != true {
                owner.presenter?.focus(id)
            }
        }
        return true
    }

    package override func resignFirstResponder() -> Bool {
        guard super.resignFirstResponder() else { return false }
        if let owner {
            owner.presenter?.setSvgFocusRing(owner: owner, node: nil)
            owner.presenter?.collections.pinsChanged()
            owner.inputCanvas?.canvasInput?.focusLeft()
            if owner.presenter?.menus.focus.quiet != true {
                owner.presenter?.blur(id)
            }
        }
        return true
    }

    /// Show the shape-following focus ring when keyboard or programmatic focus lands here.
    func keyboardFocused() {
        guard isFirstResponder, let owner else { return }
        owner.presenter?.setSvgFocusRing(owner: owner, node: id)
    }

    package override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        #if os(tvOS)
        if presses.contains(where: { $0.type == .select }), item?.pressable == true, let owner {
            owner.presenter?.supersedePress()
            owner.presenter?.press(id)
            return
        }
        #endif
        if let key = presses.first?.key {
            let held = key.modifierFlags.intersection([.command, .control, .alternate, .shift])
            if key.keyCode == .keyboardTab, held.isSubset(of: .shift),
               owner?.presenter?.moveFocus(backward: held == .shift) == true {
                return
            }
            if held.isEmpty {
                let name = NodeView.keyName(key)
                if (name == "Enter" || name == " "), item?.pressable == true, let owner {
                    owner.presenter?.supersedePress()
                    owner.presenter?.press(id)
                    return
                }
            }
        }
        super.pressesBegan(presses, with: event)
    }

    #if os(tvOS)
    package override var canBecomeFocused: Bool {
        guard let owner, let item,
              !owner.formDisabled, !owner.inert, !owner.cssVisibilityHidden, !owner.isHidden,
              owner.placedAncestor == nil,
              (item.tabIndex == nil || item.tabIndex! >= 0),
              item.focusable, !frame.isEmpty else { return false }
        return true
    }

    package override func didUpdateFocus(in context: UIFocusUpdateContext, with coordinator: UIFocusAnimationCoordinator) {
        super.didUpdateFocus(in: context, with: coordinator)
        guard let owner else { return }
        if context.nextFocusedItem === self {
            owner.presenter?.supersedePress()
            owner.presenter?.setSvgFocusRing(owner: owner, node: id)
            owner.presenter?.focus(id)
        } else if context.previouslyFocusedItem === self {
            owner.presenter?.setSvgFocusRing(owner: owner, node: nil)
            owner.presenter?.blur(id)
        }
    }
    #endif
}

/// Per-shape iOS/tvOS accessibility element under an `svg` `NodeView`.
final class SvgAccessibilityElementIOS: UIAccessibilityElement {
    weak var owner: NodeView?
    let item: SvgInteractiveItem

    init(owner: NodeView, item: SvgInteractiveItem) {
        self.owner = owner
        self.item = item
        super.init(accessibilityContainer: owner)
        isAccessibilityElement = true
        if !item.label.isEmpty {
            accessibilityLabel = item.label
        }
        if let testId = item.testId {
            accessibilityIdentifier = testId
        }
        accessibilityTraits = item.pressable ? .button : (item.isText ? .staticText : .none)
    }

    override var accessibilityFrameInContainerSpace: CGRect {
        get {
            guard let owner else { return .zero }
            return owner.presenter?.svgItemBounds(owner: owner, node: item.node) ?? .zero
        }
        set {}
    }

    override func accessibilityActivate() -> Bool {
        guard item.pressable, let owner else { return false }
        owner.presenter?.press(item.node)
        return true
    }
}

extension NodeView {
    /// Whether this `svg` currently exposes per-shape interactive accessibility elements.
    var hasSvgInteractiveAccessibility: Bool {
        kind == "svg" && presenter?.svgInteractiveItems(in: self).isEmpty == false
    }

    /// Synchronize `SvgKeyView` responders with this `svg`'s rendered interactive shapes.
    @discardableResult
    func syncSvgKeyViews() -> [SvgKeyView] {
        guard kind == "svg", let presenter else {
            if extras?.svgKeyViews.isEmpty == false { clearSvgKeyViews() }
            return []
        }
        let items = presenter.svgInteractiveItems(in: self)
        let live = Set(items.map(\.node))
        if let existing = extras?.svgKeyViews {
            for (nodeId, view) in existing where !live.contains(nodeId) {
                presenter.focusEvents.removed(nodeId)
                if view.isFirstResponder {
                    presenter.setSvgFocusRing(owner: self, node: nil)
                    _ = view.resignFirstResponder()
                }
                view.removeFromSuperview()
                extras?.svgKeyViews.removeValue(forKey: nodeId)
            }
        }
        guard !items.isEmpty else { return [] }
        let store = more
        return items.map { item in
            let view = store.svgKeyViews[item.node] ?? SvgKeyView(owner: self, id: item.node)
            store.svgKeyViews[item.node] = view
            if view.superview !== self { addSubview(view) }
            view.frame = presenter.svgItemBounds(owner: self, node: item.node) ?? .zero
            return view
        }
    }

    func svgKeyView(for nodeId: UInt32) -> SvgKeyView? {
        extras?.svgKeyViews[nodeId] ?? syncSvgKeyViews().first { $0.id == nodeId }
    }

    var focusedSvgKeyView: SvgKeyView? {
        extras?.svgKeyViews.values.first { $0.isFirstResponder }
    }

    private func clearSvgKeyViews() {
        guard let existing = extras?.svgKeyViews, !existing.isEmpty else { return }
        for (nodeId, view) in existing {
            presenter?.focusEvents.removed(nodeId)
            if view.isFirstResponder {
                presenter?.setSvgFocusRing(owner: self, node: nil)
                _ = view.resignFirstResponder()
            }
            view.removeFromSuperview()
        }
        extras?.svgKeyViews.removeAll()
    }

    /// Called right after `svg?.scene(...)` updates this `svg`'s rendered scene.
    func syncSvgFocusAfterScene() {
        guard let presenter else { return }
        let items = presenter.svg?.interactiveItems(id) ?? []
        presenter.svgFocus.sync(owner: id, items: items)
        _ = syncSvgKeyViews()
        if let focused = focusedSvgKeyView {
            if presenter.svgFocusItem(focused.id) != nil {
                presenter.setSvgFocusRing(owner: self, node: focused.id)
            } else {
                presenter.setSvgFocusRing(owner: self, node: nil)
                _ = focused.resignFirstResponder()
            }
        }
    }

    /// Clean up all SVG focus responders and registry entries when this `svg` is destroyed or parked.
    func clearSvgFocus() {
        clearSvgKeyViews()
        presenter?.svgFocus.forget(owner: id)
    }

    /// Per-shape iOS/tvOS accessibility elements for this `svg`, or `nil` when none exist.
    func svgAccessibilityChildren() -> [Any]? {
        guard kind == "svg", let presenter else { return nil }
        let items = presenter.svgInteractiveItems(in: self)
        guard !items.isEmpty else { return nil }
        return items.map { SvgAccessibilityElementIOS(owner: self, item: $0) }
    }
}

extension Presenter {
    /// Append rendered tabbable SVG shape stops of `node` into `listed` during `moveFocus`.
    func appendSvgFocusStops(of node: NodeView, into listed: inout [FocusStop], start: inout Int?) {
        guard node.kind == "svg", !node.formDisabled, !node.inert, !node.cssVisibilityHidden,
              node.bounds.width > 0, node.bounds.height > 0 else { return }
        for shape in node.syncSvgKeyViews() {
            guard let item = shape.item, shape.canBecomeFirstResponder else { continue }
            if item.tabbable {
                listed.append(.svg(node, shape))
            } else if shape.isFirstResponder {
                start = listed.count
            }
        }
    }

    /// Complete sequential Tab focus activation across mixed `NodeView` and `SvgKeyView` stops.
    func applyFocusStop(listed: [FocusStop], start: Int?, backward: Bool, fields: Bool) -> Bool {
        let order = listed.enumerated().sorted { a, b in
            let ia = a.element.tabOrder, ib = b.element.tabOrder
            let pa = ia > 0 ? ia : Int.max, pb = ib > 0 ? ib : Int.max
            return pa != pb ? pa < pb : a.offset < b.offset
        }.map(\.element)
        guard !order.isEmpty else { return false }
        let focused = order.firstIndex(where: \.isFocused)
        if fields, focused.map({ backward ? $0 == 0 : $0 == order.count - 1 }) ?? true { return false }
        let next = focused.map { (backward ? $0 - 1 + order.count : $0 + 1) % order.count } ?? (backward ? order.count - 1 : 0)
        let target = focused == nil
            ? start.map { backward ? ($0 > 0 ? listed[$0 - 1] : order[order.count - 1]) : ($0 < listed.count ? listed[$0] : order[0]) } ?? order[next]
            : order[next]
        switch target {
        case .node(let node):
            let responder: UIView = node.headerField ?? node.textArea ?? node.field ?? node.projectedReorderResponder() ?? node
            chooseFocus(node)
            let became = responder.becomeFirstResponder()
            if became, responder === node { node.keyboardFocused() }
            if became, responder.isFirstResponder { reveal(node) }
            return became
        case .svg(let owner, let shape):
            chooseFocus(owner)
            let became = shape.becomeFirstResponder()
            if became, shape.isFirstResponder {
                shape.keyboardFocused()
                reveal(owner)
            }
            return became
        }
    }

    /// Focus a rendered SVG child element by authored `id` (`focus(id)`).
    func focusSvgElement(named name: String, selectText: Bool, preventScroll: Bool) -> Bool {
        guard let entry = svgFocus.find(authoredId: name), let owner = views[entry.owner] else {
            return false
        }
        if selectText {
            session?.log("selectText \"\(name)\" refused: not a text editor")
            return true
        }
        let hidden = sequence(first: owner as UIView, next: \.superview).contains { $0.isHidden }
        let bounds = svgItemBounds(owner: owner, node: entry.item.node)
        if let reason = NavigationRules.focusRefusal(
            mounted: owner.window != nil,
            disabled: owner.formDisabled,
            zeroSize: owner.bounds.isEmpty || bounds == nil,
            hiddenAncestor: hidden,
            inertAncestor: owner.inert
        ) {
            session?.log("focus \"\(name)\" refused: \(reason)")
            return true
        }
        guard let keyView = owner.svgKeyView(for: entry.item.node), keyView.canBecomeFirstResponder else {
            session?.log("focus \"\(name)\" refused: not focusable")
            return true
        }
        chooseFocus(owner)
        #if !os(tvOS)
        session?.view?.installKeyboardProbe()
        #endif
        if becomeFocused(keyView, preventScroll: preventScroll) {
            keyView.keyboardFocused()
        } else {
            session?.log("focus \"\(name)\" refused: UIKit did not accept first responder")
        }
        return true
    }

    /// Blur a focused SVG child element (by authored `id` or bare `blur()`).
    func blurSvgElement(named name: String?) -> Bool {
        guard let (_, keyView) = focusedSvgElement() else { return false }
        if let name, keyView.item?.authoredId != name { return false }
        _ = keyView.resignFirstResponder()
        return true
    }

    /// Currently focused `SvgKeyView` and its owning `svg` `NodeView`, if any.
    func focusedSvgElement() -> (owner: NodeView, keyView: SvgKeyView)? {
        for ownerId in svgFocus.ownerIds {
            if let owner = views[ownerId], let keyView = owner.focusedSvgKeyView {
                return (owner, keyView)
            }
        }
        return nil
    }
}
#endif
