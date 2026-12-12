// @ref LLP 1021 D2 — the `popover` attribute's computed state and two-stack rules.

/// HTML's popover attribute states (https://html.spec.whatwg.org/multipage/popover.html#attr-popover).
package enum PopoverKind: Equatable {
    case auto, hint, manual

    /// Empty or `auto` -> `.auto`, `hint` -> `.hint`, any other value -> `.manual`
    /// (HTML's invalid-value default), compared ASCII case-insensitively.
    package static func of(_ value: String) -> PopoverKind {
        if value.isEmpty || asciiEquals(value, "auto") { return .auto }
        if asciiEquals(value, "hint") { return .hint }
        return .manual
    }

    /// Whether a popover holding `value` may be presented by a control the platform itself
    /// dismisses: an `NSMenu`, which Escape and an outside click close, or an alert whose cancel
    /// answers Escape. `""`, `auto` and `manual` may (for `manual`, a known difference from HTML,
    /// kept as it was). A hint may not, as it is painted, nor may a word outside the four, which
    /// reads as `manual` and so must not close on Escape or an outside click.
    package static func platformMayDismiss(_ value: String) -> Bool {
        value.isEmpty || asciiEquals(value, "auto") || asciiEquals(value, "manual")
    }

    private static func asciiEquals(_ value: String, _ lower: String) -> Bool {
        value.utf8.count == lower.utf8.count && zip(value.utf8, lower.utf8).allSatisfy { a, b in
            (a >= 65 && a <= 90 ? a + 32 : a) == b
        }
    }
}

/// Which of HTML's two dismissible popover stacks an open popover joined (`nil` for `manual`).
package enum PopoverStack: Equatable { case auto, hint }

/// HTML's two-stack transitions (LLP 1021 D2), over the open popovers a host keeps
/// and the containment it answers (`nestedIn`, `isAncestor`).
package enum PopoverStacks {
    package struct Item {
        package let id: UInt32
        package let stack: PopoverStack?
        package init(id: UInt32, stack: PopoverStack?) { self.id = id; self.stack = stack }
    }

    private static func appendNestedHints(in ancestor: UInt32, hints: [Item], seen: inout Set<UInt32>,
                                          nestedIn: (UInt32, UInt32) -> Bool, into ids: inout [UInt32]) {
        guard let low = hints.firstIndex(where: { !seen.contains($0.id) && nestedIn($0.id, ancestor) }) else { return }
        for hint in hints[low...].reversed() where seen.insert(hint.id).inserted { ids.append(hint.id) }
    }

    /// IDs to close (reverse opening order) in `stack` above `keep` (`nil` closes all),
    /// including `.hint` entries nested under any closed `.auto` entry.
    package static func closeAbove(_ keep: UInt32?, in stack: PopoverStack, open: [Item],
                                   nestedIn: (UInt32, UInt32) -> Bool) -> [UInt32] {
        let entries = open.filter { $0.stack == stack }
        let start = keep.flatMap { id in entries.firstIndex(where: { $0.id == id }).map { $0 + 1 } } ?? 0
        guard start < entries.count else { return [] }
        var ids: [UInt32] = [], seen = Set<UInt32>()
        let hints = stack == .auto ? open.filter { $0.stack == .hint } : []
        for item in entries[start...].reversed() {
            if stack == .auto { appendNestedHints(in: item.id, hints: hints, seen: &seen, nestedIn: nestedIn, into: &ids) }
            if seen.insert(item.id).inserted { ids.append(item.id) }
        }
        return ids
    }

    /// IDs to close before hiding `target` (excluding `target` itself).
    package static func closeDependents(of target: UInt32, in open: [Item],
                                        nestedIn: (UInt32, UInt32) -> Bool) -> [UInt32] {
        guard let item = open.first(where: { $0.id == target }), let stack = item.stack else { return [] }
        var ids = closeAbove(target, in: stack, open: open, nestedIn: nestedIn)
        if stack == .auto {
            var seen = Set(ids)
            appendNestedHints(in: target, hints: open.filter { $0.stack == .hint }, seen: &seen, nestedIn: nestedIn, into: &ids)
        }
        return ids
    }

    /// HTML's `hide all popovers until` (LLP 1021 D2):
    /// - `nil`: close every open `.hint` entry, then every open `.auto` entry.
    /// - an `.auto` entry: close every open `.hint` entry, then `.auto` entries above it.
    /// - a `.hint` entry: close `.hint` entries above it, then `.auto` entries above its topmost `.auto` ancestor.
    package static func hideAllUntil(_ endpoint: UInt32?, in open: [Item],
                                     nestedIn: (UInt32, UInt32) -> Bool) -> [UInt32] {
        let stack = endpoint.flatMap { id in open.first(where: { $0.id == id })?.stack }
        let keepHint: UInt32? = stack == .hint ? endpoint : nil
        let keepAuto: UInt32? = switch stack {
        case .auto: endpoint
        case .hint: endpoint.flatMap { id in open.last(where: { $0.stack == .auto && nestedIn(id, $0.id) })?.id }
        case nil: nil
        }
        let closeHint = closeAbove(keepHint, in: .hint, open: open, nestedIn: nestedIn)
        let remaining = open.filter { !closeHint.contains($0.id) }
        return closeHint + closeAbove(keepAuto, in: .auto, open: remaining, nestedIn: nestedIn)
    }

    /// HTML's `show popover` plan: IDs to close, the stack the shown popover joins, and its topmost ancestor.
    package static func showPlan(kind: PopoverKind, open: [Item], isAncestor: (UInt32) -> Bool,
                                 nestedIn: (UInt32, UInt32) -> Bool) -> (close: [UInt32], stack: PopoverStack?, ancestor: UInt32?) {
        switch kind {
        case .manual:
            return ([], nil, nil)
        case .hint:
            if let hint = open.last(where: { $0.stack == .hint && isAncestor($0.id) })?.id {
                return (hideAllUntil(hint, in: open, nestedIn: nestedIn), .hint, hint)
            }
            return (closeAbove(nil, in: .hint, open: open, nestedIn: nestedIn), .hint, nil)
        case .auto:
            if let hint = open.last(where: { $0.stack == .hint && isAncestor($0.id) })?.id {
                return (hideAllUntil(hint, in: open, nestedIn: nestedIn), .hint, hint)
            }
            let auto = open.last(where: { $0.stack == .auto && isAncestor($0.id) })?.id
            return (hideAllUntil(auto, in: open, nestedIn: nestedIn), .auto, auto)
        }
    }
}

extension NodeView {
    /// This node's popover state, or `nil` when it has no `popover` attribute.
    package var popoverKind: PopoverKind? { props["popover"].map(PopoverKind.of) }
    /// Whether the platform may dismiss this node's popover (`PopoverKind.platformMayDismiss`).
    package var platformMayDismiss: Bool { props["popover"].map(PopoverKind.platformMayDismiss) ?? false }
}
