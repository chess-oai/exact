#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// What pressing a button does to an element it names, as HTML's button
/// activation resolves it, for the commands Exact runs: the popover commands,
/// `show-modal` and `close`. A `commandfor` that names an element governs and
/// nothing falls back, even when its `command` cannot act on that element;
/// otherwise `popovertarget` acts by `popovertargetaction`. Keywords match
/// ASCII case-insensitively and untrimmed; an invalid `popovertargetaction`
/// toggles. (HTML: the button element's activation behaviour, and the popover
/// target attribute activation behaviour.)
package struct Invocation {
    package enum Action { case show, hide, toggle, showModal, close }
    package let target: NodeView
    package let action: Action

    /// Whether it can put its target up (`show`, `toggle`, `show-modal`)
    package var opens: Bool { action != .hide && action != .close }
    /// Whether it opens a popover, as a header's menu button does:
    /// `show-modal` on a `dialog` that is also a popover is no menu
    package var opensPopover: Bool { action == .show || action == .toggle }
    /// Whether it closes `target` while that shows modally or as a popover:
    /// HTML's dialog `close` closes a modal dialog, and `hide-popover` a popover.
    func closes(_ target: NodeView, modally: Bool) -> Bool {
        self.target === target && action == (modally && target.props["semanticTag"] == "dialog" ? .close : .hide)
    }

    /// What an `id` names in the session: a view, or an inline run of a
    /// paragraph (accepted as a popover `source`, refused as a command target).
    enum Named { case view(NodeView), run(UInt32) }

    /// `nil` when `source` is not a button or invokes nothing. `element`
    /// finds what an `id` names, `nil` when nothing does.
    init?(of source: NodeView, element: (String) -> Named?) {
        guard source.isButton else { return nil }
        if let name = source.props["commandfor"], !name.isEmpty, let named = element(name) {
            guard case .view(let commanded) = named else { return nil }
            let popover = commanded.props["popover"] != nil, dialog = commanded.props["semanticTag"] == "dialog"
            switch source.props["command"].map(Self.asciiLowercased) {
            case "show-popover" where popover: action = .show
            case "hide-popover" where popover: action = .hide
            case "toggle-popover" where popover: action = .toggle
            case "show-modal" where dialog: action = .showModal
            case "close" where dialog: action = .close
            default: return nil
            }
            target = commanded
            return
        }
        guard let name = source.props["popovertarget"], !name.isEmpty, case .view(let popover)? = element(name),
              popover.props["popover"] != nil else { return nil }
        switch source.props["popovertargetaction"].map(Self.asciiLowercased) {
        case "show": action = .show
        case "hide": action = .hide
        default: action = .toggle
        }
        target = popover
    }

    fileprivate static func asciiLowercased(_ s: String) -> String {
        String(String.UnicodeScalarView(s.unicodeScalars.map { (65...90).contains($0.value) ? Unicode.Scalar($0.value + 32)! : $0 }))
    }
}

extension Presenter {
    /// What `source` invokes now, resolving names among this session's views
    /// and its paragraphs' named runs (`named`).
    package func invocation(of source: NodeView) -> Invocation? {
        Invocation(of: source, element: named)
    }

    /// What an `id` names, as `document.getElementById` finds it (the
    /// kernel's `invocation::element`): of the views and paragraph runs that
    /// carry it, the first in tree order (`carriers(_:all:)`). An image in a
    /// paragraph's text (LLP 1011.002) is a view and a run both: one element,
    /// a view. Carriers under no root, as a leaving view is, come after the
    /// rest, the lowest id first. An `option` and a native button's face are
    /// drawn by their control and reach this host as neither (`option_part`
    /// in host/apple/src), so the `id` one carries is not seen: only a shared
    /// `id` can tell (LLP 1021 §4).
    func named(_ name: String) -> Invocation.Named? {
        let viewIDs = chrome.named[name] ?? [], runIDs = chrome.inlineNamed[name] ?? []
        let view = { (id: UInt32) in self.views[id].map(Invocation.Named.view) }
        if runIDs.isSubset(of: viewIDs), viewIDs.count < 2 { return viewIDs.first.flatMap(view) }
        if viewIDs.isEmpty, runIDs.count == 1, let only = runIDs.first { return .run(only) }
        guard let first = carriers(name, all: false).first ?? viewIDs.union(runIDs).min() else { return nil }
        return viewIDs.contains(first) ? view(first) : .run(first)
    }

    /// The views and paragraph runs under a root that carry `name` as their
    /// `id`, in tree order (`ChromeIndex.walk`): a paragraph's runs in their
    /// order, which places its images among its text. Only the first unless `all`.
    private func carriers(_ name: String, all: Bool) -> [UInt32] {
        let carriers = chrome.carriers(name), owners = Set(carriers.compactMap { inlineOwners[$0]?.owner })
        var found: [UInt32] = [], seen = Set<UInt32>()
        chrome.walk { id in
            if carriers.contains(id), seen.insert(id).inserted { found.append(id) }
            if owners.contains(id) {
                for run in views[id]?.inlineText ?? [] where carriers.contains(run.id) && seen.insert(run.id).inserted { found.append(run.id) }
            }
            return !all && !found.isEmpty
        }
        return found
    }

    /// The view an `id` names (`named`); nil when it names a run, or nothing.
    package func element(named name: String) -> NodeView? {
        guard case .view(let view)? = named(name) else { return nil }
        return view
    }

    /// The popover source an `id` names (`exact_kernel::invocation::source`):
    /// a view, or an inline run together with its paragraph host.
    package func popoverSource(named name: String) -> (view: NodeView, run: UInt32?)? {
        switch named(name) {
        case .view(let view): return (view, nil)
        case .run(let id):
            guard let host = textHost(id) else { return nil }
            return (host, id)
        case nil: return nil
        }
    }

    /// The journal's line when an action's `command` names `name` and more
    /// than one element under a root carries that `id`
    /// (`invocation::duplicate_note`).
    func duplicateNote(_ command: String, _ name: String) -> String? {
        guard chrome.carriers(name).count > 1 else { return nil }
        let count = carriers(name, all: true).count
        return count > 1 ? "\(command) \"\(name)\": \(count) elements have that id; it names the first in tree order" : nil
    }

    /// Says in the journal which of a command's `id`s, its target's and its
    /// `source`'s, more than one element carries (`duplicateNote`).
    func noteSharedIDs(_ command: String, _ args: [Any]) {
        for (index, label) in [command, "\(command) source"].enumerated() where index < args.count {
            if let name = args[index] as? String, let note = duplicateNote(label, name) { session?.log(note) }
        }
    }

    #if !os(macOS)
    /// Contact can precede the press handler that mounts a named popover.
    /// Resolved targets retain their menu or overlay's existing feedback.
    func showsPopoverPress(of source: NodeView) -> Bool {
        if let invocation = invocation(of: source) {
            return invocation.opensPopover && !menus.pullsDown(invocation.target)
        }
        guard source.isButton else { return false }
        if let name = source.props["commandfor"], !name.isEmpty {
            if named(name) != nil { return false }
            if ["show-popover", "toggle-popover"].contains(source.props["command"].map(Invocation.asciiLowercased) ?? "") { return true }
        }
        guard let name = source.props["popovertarget"], !name.isEmpty, named(name) == nil else { return false }
        return source.props["popovertargetaction"].map(Invocation.asciiLowercased) != "hide"
    }
    #endif

}


extension Presenter {
    /// HTML chooses the first button, whether or not it names a target.
    /// Inline links and native controls own their activation before that button.
    func activationButton(from source: NodeView, inline id: UInt32? = nil) -> NodeView? {
        if let id {
            var run = inlineText(id)
            while let current = run {
                if !(current.props["href"] ?? "").isEmpty { return nil }
                run = inlineText(current.parent)
            }
        }
        guard !source.inert else { return nil }
        var at: KeyPlatformView? = source
        while let view = at {
            if let node = view as? NodeView {
                if node.disabled || node.authoredInert || !(node.props["href"] ?? "").isEmpty { return nil }
                if node.isButton { return node }
                if node.kind == "control" || node.field != nil || node.textArea != nil { return nil }
            }
            #if os(macOS)
            at = eventParent(of: view)
            #else
            at = listenerParent(of: view) ?? view.superview
            #endif
        }
        return nil
    }

    func dispatchPressHandler(_ id: UInt32, from original: NodeView?, at point: CGPoint? = nil, bubbled: Bool = false) {
        if let original, original.isButton, !original.handlers.contains("press") {
            let check = point ?? (bubbled ? nil : buttonAncestorCentre(of: original))
            if let listener = buttonPressListener(above: original, at: check, pointer: point != nil) { onPress?(listener.id) }
        } else { onPress?(id) }
    }

    private func buttonAncestorCentre(of source: NodeView) -> CGPoint? {
        #if os(macOS)
        return nil
        #else
        guard source.isNativeButton, source.window != nil, !source.bounds.isEmpty, !source.isHiddenOrHiddenAncestor,
              segments.control(of: source.id) == nil else { return nil }
        return source.drawnPoint(CGPoint(x: source.bounds.midX, y: source.bounds.midY))
        #endif
    }

    /// A button's click reaches a handler above it even when the button owns
    /// its invocation, through a `portal` mover's declaration (LLP 1013.002
    /// D1). Invocation ownership stays with the originating button.
    func buttonPressListener(above source: NodeView, at point: CGPoint? = nil, pointer: Bool = false) -> NodeView? {
        var child: KeyPlatformView = source, crossed = false, declared = false
        func parent(of view: KeyPlatformView) -> KeyPlatformView? {
            if let parent = declaredParent(of: view) { declared = true; return parent }
            #if os(macOS)
            return eventParent(of: view)
            #else
            return listenerParent(of: view)
            #endif
        }
        while let view = parent(of: child) {
            crossed = crossed || view !== child.superview
            child = view
            guard let node = view as? NodeView else { continue }
            // Past a declaration, inertness is the shown tree's, which the hit read (LLP 1013.002 D1).
            guard !node.disabled, declared || !node.authoredInert else { return nil }
            if node.handlers.contains("press") {
                if let point, !crossed {
                    #if os(macOS)
                    let inside = pointer ? node.pressInside(point) : node.bounds.contains(node.local(point))
                    #else
                    let inside = pointer ? node.pressInside(at: point) : node.bounds.contains(node.local(point))
                    #endif
                    if !inside { return nil }
                }
                return node
            }
        }
        return nil
    }
}

extension ExactSession {
    func wireFieldAndKeyEvents() {
        presenter.fieldSelections.onChange = { [unowned self] id, value, selection in
            let batch = runtime.fieldEvent(id, 52, selection.payload(value), now: now())
            #if os(macOS)
            if presenter.views[id]?.fieldComposing != true {
                applyAppKitEvent(batch)
                return
            }
            #endif
            apply(batch)
        }
        presenter.onInput = { [unowned self] id, value in resumeAct(presenter.fieldSelections.takeEditAct(id)) {
            if let edit = presenter.fieldSelections.input(id), let selection = presenter.fieldSelections.reported(id, value) {
                #if os(macOS)
                let unlessEmpty = clock == nil && !ExactEnv.agentFreezes
                    && !edit.isComposing && presenter.views[id]?.fieldComposing == false
                #else
                let unlessEmpty = false
                #endif
                applyInput(runtime.fieldEvent(id, 54, edit.payload(value, selection), now: now()), unlessEmpty: unlessEmpty)
            } else { applyInput(runtime.input(id, value, selection: presenter.fieldSelections.reported(id, value), now: now())) }
        } }
        presenter.fieldSelections.onBeforeInput = { [unowned self] id, value, selection, edit in
            applyInput(runtime.fieldEvent(id, 53, edit.payload(value, selection), now: now()), at: id, unlessEmpty: true)
        }
        presenter.fieldSelections.onCompositionStart = { [unowned self] id, value in
            applyInput(runtime.fieldEvent(id, 74, value, now: now()), at: id)
        }
        presenter.fieldSelections.onCompositionEnd = { [unowned self] id, value in
            applyInput(runtime.fieldEvent(id, 75, value, now: now()), at: id)
        }
        presenter.onKey = { [unowned self] id, press in
            applyInput(runtime.key(id, press.payload, up: press.up, capture: press.capture, now: now()), at: id, unlessEmpty: !press.up)
        }
    }

    /// Applies a batch a person's input caused: a press, an edit, a key, a
    /// pointer's hover, press or drag, the platform's Back, a followed link.
    /// The batch carries when the input happened, so a navigation it makes
    /// is the person's and timed from then, and on iOS a glass it adds to a
    /// group in the window materializes, as
    /// UIKit's does when an app sets it in an animation. What `apply` lands
    /// before it (a published reply or tick) and a timer due after it carry
    /// none: their glass is drawn at once. So do events the app's own script
    /// can cause as well as a person: focus, a selection, a scroll, a
    /// dialog's close and a popover's `toggle`.
    /// A native edit or wheel event can skip presentation if the app leaves
    /// the view and its schedule unchanged.
    // Input without a touch hit test still installs ownership before its runner call.
    package func applyInput(_ input: @autoclosure () -> Batch, at id: UInt32? = nil, unlessEmpty: Bool = false) {
        applyInput(at: id, unlessEmpty: unlessEmpty) { input() }
    }

    /// `applyInput` of a runner call that can refuse (`nil`), which applies
    /// nothing; the batch applied, if any.
    @discardableResult
    package func applyInput(at id: UInt32? = nil, unlessEmpty: Bool = false, _ input: () -> Batch?) -> Batch? {
        // The window's dispatch of the person's key, wheel or pointer event makes it their act (`WindowActs`)
        #if os(iOS)
        if currentAct == nil, !NavigationMarks.shared.actingForProgram, let window = WindowActs.current {
            var applied: Batch?
            within(window.act(for: self)) { applied = applyInput(at: id, unlessEmpty: unlessEmpty, input) }
            return applied
        }
        #endif
        showBudgetWarning(nil)
        #if os(iOS)
        presenter.navigation.finishBootOwner()
        #endif
        if clock == nil { followOffset() } // (the input reads the date: after a sleep, a press can come before any frame)
        let happened = NavigationMarks.shared.inputHappened(taken: CACurrentMediaTime())
        guard var batch = input() else { return nil }
        batch.input = happened
        #if os(macOS)
        if unlessEmpty { applyAppKitEvent(batch); return batch }
        #endif
        apply(batch)
        return batch
    }

    /// Dispatches kind 38 (`drop`) under reveal tracking: whether it reached the runner. It did not when the
    /// session does not admit it, the call reached no runtime (`busy`, `held`), or the bridge refused it
    /// (`refused`: malformed, or none of its files could be sized, `src/documents.rs`). An error the batch carries
    /// beside it, from work due before it or from its own action, leaves it taken, as a DOM `drop` whose listener
    /// throws is followed by no `dragleave`.
    func deliverDrop(_ id: UInt32, _ line: String) -> Bool {
        guard let batch = applyInput(at: id, { runtime.clipboard(id, 38, line, now: now()) }) else { return false }
        return !batch.refused && !batch.busy && !batch.held
    }

    /// The row of a split's list the press being sent is, which its batch carries (`Batch.splitPress`,
    /// SplitMac.swift); iOS's split leaves its selection to UIKit.
    var pressSplitRow: (row: UInt32, list: UInt32, item: SplitItem?)? {
        #if os(macOS)
        presenter.pressSplitRow
        #else
        nil
        #endif
    }
}

#if os(iOS) || os(tvOS)
import UIKit

/// Deferred presses from native navigation bar controls (`BarPress`,
/// `SegmentPress`, `HeaderTitleView`): queued onto the next main-queue turn so
/// UIKit finishes its control dispatch before Exact applies a batch, without
/// depending on `ExactNativeViews` (which release apps without native modules
/// do not link).
final class DeferredPresses {
    /// Each press and what a reset that drops it releases (`ExactSession.releaseAct`).
    private var queue: [(work: () -> Void, dropped: () -> Void)] = []
    private var scheduled = false
    var inFlight: Int { queue.count }

    func enqueue(_ work: @escaping () -> Void, dropped: @escaping () -> Void = {}) {
        queue.append((work, dropped))
        guard !scheduled else { return }
        scheduled = true
        DispatchQueue.main.async { [weak self] in
            self?.scheduled = false
            self?.drain()
        }
    }

    func drain() {
        guard !queue.isEmpty else { return }
        let batch = queue
        queue.removeAll(keepingCapacity: true)
        for press in batch { press.work() }
    }

    func reset() {
        let dropped = queue
        queue.removeAll()
        for press in dropped { press.dropped() }
    }
}

extension Presenter {
    /// Enqueue `work` on the next main-queue turn as a native bar control's tap,
    /// preserving the person's input origin across the turn (LLP 1132 D1). It is
    /// part of the person's act it is enqueued in, or else, when the person made
    /// it, an act of its own: a bar button's action (LLP 1123 D6).
    package func enqueueBarWork(origin: NavigationMarks.Origin = NavigationMarks.shared.personNow(), _ work: @escaping () -> Void) {
        let act = session?.carryAct()
        deferredPresses.enqueue({ [weak self] in
            NavigationMarks.shared.acting(origin) {
                guard let session = self?.session else { return work() }
                if act == nil, case .person = origin { session.personAct(work) } else { session.resumeAct(act, work) }
            }
        }, dropped: { [weak self] in self?.session?.releaseAct(act) })
    }

    /// Press `id` on the next main-queue turn as a native bar control's tap:
    /// carries the person's input origin across the turn (LLP 1132 D1) and works
    /// whether or not `ExactNativeViews` is linked.
    package func pressFromBar(_ id: UInt32, origin: NavigationMarks.Origin = NavigationMarks.shared.personNow()) {
        guard let node = views[id], node.handlers.contains("press"), !node.disabled, !node.inert else { return }
        enqueueBarWork(origin: origin) { [weak self, weak node] in
            guard let self, let node, self.views[id] === node,
                  node.handlers.contains("press"), !node.disabled, !node.inert else { return }
            self.press(id)
        }
    }

    /// A hatch's act on an authored element, as the DOM's: `click()` presses
    /// it as a tap does, `focus()` and `blur()` follow the focus rules. Each
    /// is queued (`ElementHatches.later`) and runs on a later turn. False when refused.
    package func hatchAct(_ id: UInt32, _ action: UInt32, _ origin: NavigationMarks.Origin = .program) -> Bool {
        guard let node = views[id] else { return false }
        switch action {
        case 0:
            guard node.handlers.contains("press"), !node.disabled else { return false }
            // Still the node it was when asked: a reload restarts node ids.
            return elements.later(id, "click") { [weak self, weak node] in
                guard let self, let node, self.views[id] === node else { return }
                self.session?.log("hatch \(node.props["hatch"].map { "element \($0) #\(id)" } ?? "node #\(id)"): click (delivery: hatch)")
                NavigationMarks.shared.acting(origin) { self.press(id) }
            }
        case 1:
            return elements.later(id, "focus") { [weak self, weak node] in
                if let self, let node, self.views[id] === node { self.focusNode(node) }
            }
        case 2:
            return elements.later(id, "blur") { [weak self, weak node] in
                guard let self, let node, self.views[id] === node else { return }
                #if os(iOS)
                self.cancelFocusForTabMove(of: node)
                #endif
                _ = (node.textArea ?? node.field ?? node).resignFirstResponder()
            }
        default: return false
        }
    }
}
#endif
