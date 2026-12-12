// DOM's bubbling focus transition, shared by AppKit and UIKit. Native first
// responders notify the presenter even when only an ancestor listens.
#if os(macOS) || os(iOS) || os(tvOS)
#if os(macOS)
import AppKit
private typealias FocusPlatformView = NSView
#else
import UIKit
private typealias FocusPlatformView = UIView
#endif

private struct FocusSnapshot {
    let node: UInt32
    let name: String
    let path: [UInt32]
    let inbound: [UInt32]
    let outbound: [UInt32]
}

extension Presenter {
    /// A bubbling `focusin` or `focusout` at a listening ancestor: the
    /// listener, the kind, the target's `id`, the related node's, and whether
    /// the related node is the listener or inside it.
    var onFocusEvent: ((UInt32, String, String, String?, Bool) -> Void)? {
        get { focusEvents.onEvent }
        set { focusEvents.onEvent = newValue }
    }
    package func focus(_ id: UInt32) {
        #if os(iOS)
        if carriesFocus(id) { return }
        if carriedFocus != nil { releaseCarriedFocus() }
        #endif
        #if os(iOS)
        navigation.finishBootOwner()
        #endif
        #if os(macOS)
        tabStart = nil
        #endif
        if focusEvents.focused != id || focusEvents.blurring != nil {
            session?.canvases.reconcileFocus(focused: views[id])
        }
        focusEvents.focus(id)
        #if os(iOS)
        session?.view?.setNeedsLayout()
        #endif
        MainActor.assumeIsolated { HeldState.focusMoved(to: textHost(id)) } // the focus coming into a held focus's node or leaving it lets it go (HeldState.swift)
    }
    package func blur(_ id: UInt32) {
        #if os(iOS) || os(tvOS)
        if menus.preservesFocus(id) { return }
        #if os(iOS)
        if carriesFocus(id) { carriedFocus?.resigned = true; return }
        #endif
        #endif
        focusEvents.blur(id)
        #if os(iOS)
        session?.view?.setNeedsLayout()
        #endif
        // (After the turn: the focus that comes next, so one moving within the node keeps its hold.)
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated { HeldState.focusMoved(to: self?.focusedNode) }
            #if os(iOS)
            self?.session?.view?.syncKeyboardFocus()
            #endif
        }
    }
}

final class FocusEvents {
    private weak var presenter: Presenter?
    var onEvent: ((UInt32, String, String, String?, Bool) -> Void)?
    private var current: FocusSnapshot?
    private var pending: FocusSnapshot? {
        didSet { if (oldValue == nil) != (pending == nil) { Self.owing += pending == nil ? -1 : 1 } }
    }
    /// How many presenters owe a `focusout` (`deliverOwed`): an event monitor asks them only then.
    nonisolated(unsafe) private(set) static var owing = 0

    init(_ presenter: Presenter) { self.presenter = presenter }
    deinit { if pending != nil { Self.owing -= 1 } }
    func reset() { current = nil; pending = nil }
    /// The node that has the focus, as the page was told.
    var focused: UInt32? { current?.node }
    var blurring: UInt32? { pending?.node }

    private func snapshot(_ id: UInt32) -> FocusSnapshot? {
        guard let presenter, let view = presenter.textHost(id) else { return nil }
        var path: [UInt32] = [], inbound: [UInt32] = [], outbound: [UInt32] = []
        let svgEntry = presenter.svgFocusItem(id)?.item
        if svgEntry != nil { path.append(id) }
        var run = presenter.inlineText(id)
        while let current = run {
            path.append(current.id)
            if current.handlers.contains("focusin") { inbound.append(current.id) }
            if current.handlers.contains("focusout") { outbound.append(current.id) }
            run = presenter.inlineText(current.parent)
        }
        var cursor: FocusPlatformView? = view
        while let next = cursor {
            if let node = next as? NodeView {
                path.append(node.id)
                if node.handlers.contains("focusin") { inbound.append(node.id) }
                if node.handlers.contains("focusout") { outbound.append(node.id) }
            }
            // Its authored parent, across a native container's view (LLP 1123 D2)
            cursor = presenter.declaredParent(of: next) ?? presenter.eventParent(of: next)
        }
        return FocusSnapshot(node: id, name: svgEntry?.authoredId ?? (presenter.inlineText(id)?.props ?? view.props)["id"] ?? "", path: path, inbound: inbound, outbound: outbound)
    }

    private func named(_ state: FocusSnapshot) -> FocusSnapshot {
        guard let presenter, let view = presenter.textHost(state.node) else { return state }
        let name = presenter.svgFocusItem(state.node)?.item.authoredId ?? (presenter.inlineText(state.node)?.props ?? view.props)["id"] ?? ""
        return FocusSnapshot(node: state.node, name: name, path: state.path,
                             inbound: state.inbound, outbound: state.outbound)
    }

    /// `related` is the node focus moves to (`focusout`) or from (`focusin`).
    /// Each listener's `within` is whether its declaration path (LLP 1013.002
    /// D1) holds that node as the event reaches it, after the handlers before
    /// it: a `blur` that removed it leaves it inside nothing, as the DOM's
    /// `contains` reads it.
    private func emit(_ state: FocusSnapshot, entering: Bool, related: FocusSnapshot?, afterBlur: Bool = false) {
        guard let presenter else { return }
        let kind = entering ? "focusin" : "focusout"
        let path = entering ? state.inbound : state.outbound
        // A handler, or the batch this waits for, may renew a list row on the path for another item (`still`).
        let incarnations = path.map { presenter.textHost($0)?.incarnation }
        presenter.afterBatch { [weak self, weak presenter] in
            // (A focus a reset moves, a sheet it dismisses giving it back, is the old tree's: never the runtime replacing it.)
            guard let presenter, !presenter.resetting else { return }
            let enclosingStopped = presenter.propagationStopped
            defer { presenter.propagationStopped = enclosingStopped }
            presenter.propagationStopped = false
            // A blur may detach its subtree before focusout starts. Its old
            // connected ancestors are no longer on that event's path.
            let detached = afterBlur && presenter.textHost(state.node) == nil
            let detachedPath = detached ? Set(state.path.prefix { presenter.textHost($0) == nil }) : []
            let reaches = { (id: UInt32, incarnation: UInt64?) in incarnation.map { presenter.textHost(id)?.still($0) == true } ?? false }
            for (id, incarnation) in zip(path, incarnations) where detached ? detachedPath.contains(id) : reaches(id, incarnation) {
                let within = related.flatMap { self?.snapshot($0.node) }?.path.contains(id) ?? false
                Self.allowingFocusScroll { presenter.onFocusEvent?(id, kind, state.name, related?.name, within) }
                if presenter.propagationStopped { break }
            }
        }
    }

    private func direct(_ id: UInt32, entering: Bool) {
        presenter?.afterBatch { [weak presenter] in
            guard let presenter, !presenter.resetting else { return }
            let handles: Bool
            if let item = presenter.svgFocusItem(id)?.item {
                handles = entering ? item.hearsFocus : item.hearsBlur
            } else {
                handles = (presenter.inlineText(id)?.handlers ?? presenter.views[id]?.handlers ?? []).contains(entering ? "focus" : "blur")
            }
            guard handles else { return }
            Self.allowingFocusScroll { if entering { presenter.onFocus?(id) } else { presenter.onBlur?(id) } }
        }
    }

    private static func allowingFocusScroll(_ body: () -> Void) {
        #if os(macOS)
        body()
        #else
        ScrollView.allowingFocusScroll(body)
        #endif
    }

    // (Nothing a reset moves is kept: the old tree's focus, never the replacing tree's to blur or skip.)
    func focus(_ id: UInt32) {
        guard presenter?.resetting != true, let next = snapshot(id) else { return }
        if current?.node == id, pending == nil { return }
        let old = (pending ?? current).map { named($0) }
        pending = nil
        current = next
        // A node blurred and focused again had no other element on either side.
        let other = old?.node == id ? nil : old
        if let old { emit(old, entering: false, related: other == nil ? nil : next, afterBlur: true) }
        direct(id, entering: true)
        emit(next, entering: true, related: other)
    }

    func blur(_ id: UInt32) {
        guard presenter?.resetting != true, current?.node == id, let old = current else { return }
        current = nil
        pending = named(old)
        direct(id, entering: false)
        // Its `focusout` waits for the focus that comes next in the same responder change, whose
        // node it names as its related target (`focus`), and goes alone once nothing does.
        DispatchQueue.main.async { [weak self] in self?.deliverOwed() }
    }

    func removed(_ id: UInt32) {
        // Blur already began this transition. Wait for its related responder,
        // or flush, even if its handler removes the old views in the meantime.
        if pending?.path.contains(id) == true { return }
        guard presenter?.resetting != true, let old = current, old.path.contains(id) else { return }
        current = nil
        pending = nil
        emit(named(old), entering: false, related: nil)
    }

    func removed(all ids: Set<UInt32>) {
        guard presenter?.resetting != true, let old = current else { return }
        if let pending, pending.path.contains(where: ids.contains) { return }
        guard old.path.contains(where: ids.contains) else { return }
        current = nil
        pending = nil
        emit(named(old), entering: false, related: nil)
    }

    /// The `focusout` a blur owes when no focus followed it. It follows the `blur` (UI Events
    /// §3.3.2, "Focus Event Order"), so it goes at the main queue's next turn or before the next
    /// input event, whichever comes first: AppKit can dispatch a queued event before that turn.
    func deliverOwed() {
        guard let old = pending else { return }
        pending = nil
        emit(named(old), entering: false, related: nil, afterBlur: true)
    }
}
#endif
