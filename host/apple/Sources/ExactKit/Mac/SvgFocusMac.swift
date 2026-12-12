// macOS SVG shape focus responder, Tab traversal integration, focus(id)/blur(id),
// keyboard press activation, and per-shape NSAccessibilityElement support
// (LLP 1055.000 D17). Uses public AppKit APIs only.
#if os(macOS)
import AppKit

/// Lightweight AppKit responder standing for one rendered interactive SVG
/// element inside an `svg` `NodeView` (mirroring `InlineKeyView`).
final class SvgKeyView: NSView {
    weak var owner: NodeView?
    let id: UInt32
    var item: SvgInteractiveItem? { owner?.presenter?.svgFocusItem(id)?.item }
    var tabOrder: Int { item?.tabOrder ?? 0 }

    init(owner: NodeView, id: UInt32) {
        self.owner = owner
        self.id = id
        super.init(frame: .zero)
        focusRingType = .none
        autoresizingMask = [.width, .height]
        setAccessibilityElement(false)
        setAccessibilityHidden(true)
    }

    required init?(coder: NSCoder) { nil }
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override var acceptsFirstResponder: Bool {
        guard let owner, let item,
              !owner.held, !owner.formDisabled, !owner.inert,
              !owner.isHiddenOrHasHiddenAncestor, !owner.cssVisibilityHidden,
              item.focusable,
              owner.presenter?.svgItemBounds(owner: owner, node: id) != nil else { return false }
        return true
    }

    override var canBecomeKeyView: Bool {
        guard acceptsFirstResponder, let item else { return false }
        if let index = item.tabIndex { return index >= 0 }
        return KeyboardNavigation.on || item.takesKeysOfItsOwn
    }

    override func becomeFirstResponder() -> Bool {
        guard acceptsFirstResponder, super.becomeFirstResponder() else { return false }
        if let owner {
            owner.presenter?.collections.pinsChanged()
            owner.inputCanvas?.canvasInput?.focused()
            if owner.presenter?.focusByPointer != true {
                owner.presenter?.setSvgFocusRing(owner: owner, node: id)
            }
            owner.presenter?.focus(id)
            if let ax = owner.svgAccessibilityElement(for: id) {
                NodeView.postAccessibility(ax, .focusedUIElementChanged)
            }
        }
        return true
    }

    override func resignFirstResponder() -> Bool {
        guard super.resignFirstResponder() else { return false }
        if let owner {
            owner.presenter?.setSvgFocusRing(owner: owner, node: nil)
            owner.presenter?.collections.pinsChanged()
            owner.inputCanvas?.canvasInput?.focusLeft()
            owner.presenter?.blur(id)
        }
        return true
    }

    override func keyDown(with event: NSEvent) {
        guard event.modifierFlags.intersection([.command, .control, .option]).isEmpty else {
            super.keyDown(with: event)
            return
        }
        let key = NodeView.keyName(event)
        if key == "Tab", let window {
            owner?.presenter?.tab(from: self, back: event.modifierFlags.contains(.shift), in: window)
        } else if (key == "Enter" || key == " "), item?.pressable == true {
            owner?.presenter?.press(id)
        } else {
            super.keyDown(with: event)
        }
    }
}

/// Per-shape macOS accessibility element under an `svg` `NodeView`.
final class SvgAccessibilityElementMac: NSAccessibilityElement, InspectionOwned {
    weak var owner: NodeView?
    let item: SvgInteractiveItem
    var inspectionViewId: UInt32? { item.node }

    init(owner: NodeView, item: SvgInteractiveItem) {
        self.owner = owner
        self.item = item
        super.init()
        setAccessibilityParent(owner)
        setAccessibilityRole(item.pressable ? .button : (item.isText ? .staticText : .group))
        if !item.label.isEmpty {
            setAccessibilityLabel(item.label)
            if item.isText && !item.pressable {
                setAccessibilityValue(item.label)
            }
        }
        if let testId = item.testId {
            setAccessibilityIdentifier(testId)
        }
    }

    override func accessibilityFrame() -> NSRect {
        guard let owner,
              let window = owner.window,
              let local = owner.presenter?.svgItemBounds(owner: owner, node: item.node) else {
            return .zero
        }
        let inWindow = owner.convert(local, to: nil)
        return window.convertToScreen(inWindow)
    }

    override func isAccessibilityFocused() -> Bool {
        guard let owner, let responder = owner.window?.firstResponder as? SvgKeyView else { return false }
        return responder.owner === owner && responder.id == item.node
    }

    override func setAccessibilityFocused(_ focused: Bool) {
        guard let owner, let window = owner.window else { return }
        if focused {
            if let keyView = owner.svgKeyView(for: item.node), keyView.acceptsFirstResponder {
                _ = window.makeFirstResponder(keyView)
            }
        } else if isAccessibilityFocused() {
            _ = window.makeFirstResponder(nil)
        }
    }

    override func accessibilityPerformPress() -> Bool {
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

    /// Synchronize `SvgKeyView` responders with this `svg`'s live rendered interactive shapes.
    @discardableResult
    func syncSvgKeyViews() -> [SvgKeyView] {
        guard kind == "svg", let presenter else {
            if !svgKeyViews.isEmpty { clearSvgKeyViews() }
            return []
        }
        let items = presenter.svgInteractiveItems(in: self)
        let live = Set(items.map(\.node))
        for (nodeId, view) in svgKeyViews where !live.contains(nodeId) {
            presenter.focusEvents.removed(nodeId)
            if view.window?.firstResponder === view {
                presenter.setSvgFocusRing(owner: self, node: nil)
                view.window?.makeFirstResponder(nil)
            }
            view.removeFromSuperview()
            svgKeyViews.removeValue(forKey: nodeId)
        }
        return items.map { item in
            let view = svgKeyViews[item.node] ?? SvgKeyView(owner: self, id: item.node)
            svgKeyViews[item.node] = view
            if view.superview !== self { addSubview(view) }
            view.frame = bounds
            return view
        }
    }

    func svgKeyView(for nodeId: UInt32) -> SvgKeyView? {
        svgKeyViews[nodeId] ?? syncSvgKeyViews().first { $0.id == nodeId }
    }

    private func clearSvgKeyViews() {
        for (nodeId, view) in svgKeyViews {
            presenter?.focusEvents.removed(nodeId)
            if view.window?.firstResponder === view {
                presenter?.setSvgFocusRing(owner: self, node: nil)
                view.window?.makeFirstResponder(nil)
            }
            view.removeFromSuperview()
        }
        svgKeyViews.removeAll()
        svgAccessibility = nil
    }

    /// Called right after `svg?.scene(...)` updates this `svg`'s rendered scene.
    func syncSvgFocusAfterScene() {
        guard let presenter else { return }
        let items = presenter.svg?.interactiveItems(id) ?? []
        presenter.svgFocus.sync(owner: id, items: items)
        svgAccessibility = nil
        _ = syncSvgKeyViews()
        presenter.keyViewLoopStale = true
        if let focused = window?.firstResponder as? SvgKeyView, focused.owner === self {
            if presenter.svgFocusItem(focused.id) != nil {
                if presenter.focusByPointer != true {
                    presenter.setSvgFocusRing(owner: self, node: focused.id)
                }
            } else {
                presenter.setSvgFocusRing(owner: self, node: nil)
                window?.makeFirstResponder(nil)
            }
        }
    }

    /// Clean up all SVG focus responders and registry entries when this `svg` is destroyed or renewed.
    func clearSvgFocus() {
        clearSvgKeyViews()
        presenter?.svgFocus.forget(owner: id)
    }

    /// Cached per-shape macOS accessibility elements for this `svg`, or `nil` when none exist.
    func svgAccessibilityChildren() -> [NSAccessibilityElement]? {
        guard kind == "svg", let presenter else { return nil }
        let items = presenter.svgInteractiveItems(in: self)
        guard !items.isEmpty else {
            svgAccessibility = nil
            return nil
        }
        if let kept = svgAccessibility, kept.items == items {
            return kept.elements
        }
        let elements = items.map { SvgAccessibilityElementMac(owner: self, item: $0) }
        svgAccessibility = (items, elements)
        return elements
    }

    func svgAccessibilityElement(for nodeId: UInt32) -> SvgAccessibilityElementMac? {
        svgAccessibilityChildren()?.first { ($0 as? SvgAccessibilityElementMac)?.item.node == nodeId } as? SvgAccessibilityElementMac
    }
}

extension Presenter {
    /// Focus a rendered SVG child element by authored `id` (`focus(id)`).
    func focusSvgElement(named name: String, selectText: Bool) -> Bool {
        guard let entry = svgFocus.find(authoredId: name), let owner = views[entry.owner] else {
            return false
        }
        if selectText {
            session?.log("selectText \"\(name)\" refused: not a text editor")
            return true
        }
        guard let window = owner.window,
              !owner.formDisabled, !owner.inert, !owner.cssVisibilityHidden,
              !owner.isHiddenOrHasHiddenAncestor,
              owner.bounds.width > 0, owner.bounds.height > 0,
              svgItemBounds(owner: owner, node: entry.item.node) != nil,
              let keyView = owner.svgKeyView(for: entry.item.node),
              keyView.acceptsFirstResponder else {
            return true
        }
        _ = window.makeFirstResponder(keyView)
        return true
    }

    /// Blur a focused SVG child element by authored `id` (`blur(id)`).
    func blurSvgElement(named name: String) -> Bool {
        guard let window = frontWindow,
              let focused = window.firstResponder as? SvgKeyView,
              focused.item?.authoredId == name else {
            return false
        }
        window.makeFirstResponder(nil)
        return true
    }
}
#endif
