// @ref LLP 1021 D2 — HTML's two dismissible popover stacks (`auto` and `hint`) on iOS and tvOS.
#if os(iOS) || os(tvOS)
import UIKit

extension MenuHost {
    typealias Stacked = (node: NodeView, kind: PopoverKind, stack: PopoverStack, order: Int, source: NodeView?)

    struct SettledShow {
        let stack: PopoverStack?
        let ancestor: UInt32?
    }

    /// Maximum handler-induced replans before a show is refused (matches macOS `MenuHost.showPlanRounds`).
    private static let showPlanRounds = 8

    private func inModalScope(_ node: NodeView, source: NodeView?, modal: NodeView?) -> Bool {
        guard let modal, let presenter else { return true }
        return presenter.shortcutWithin(node, modal) || source.map { presenter.shortcutWithin($0, modal) } == true
    }

    /// Open stacked (`auto` and `hint`) popovers in opening order, optionally scoped to the front modal.
    func stacked(aboveModalOnly: Bool = false) -> [Stacked] {
        guard let presenter else { return [] }
        let modal = aboveModalOnly ? presenter.shortcutModal : nil
        var items: [Stacked] = []
        for entry in agentOpen.values {
            guard let stack = entry.stack, let pop = entry.popover, live(pop) else { continue }
            let source = entry.source.flatMap { presenter.views[$0] }
            guard inModalScope(pop, source: source, modal: modal) else { continue }
            items.append((pop, entry.kind, stack, entry.order, source))
        }
        if let menu = barMenu, let stack = menu.stack, let pop = menu.popover, live(pop),
           let kind = pop.popoverKind, kind != .manual {
            let source = menu.invoker.flatMap { live($0) ? $0 : nil }
            if inModalScope(pop, source: source, modal: modal) {
                items.append((pop, kind, stack, menu.order, source))
            }
        }
        return items.sorted { $0.order < $1.order }
    }

    func stackItems(_ open: [Stacked]) -> [PopoverStacks.Item] {
        open.map { PopoverStacks.Item(id: $0.node.id, stack: $0.stack) }
    }

    /// Logical ancestor chain walking through lifted popovers, sheets and routes via `listenerParent`.
    private func ancestors(of view: UIView) -> UnfoldFirstSequence<UIView> {
        sequence(first: view, next: { self.presenter?.listenerParent(of: $0) })
    }

    /// HTML's `nearest inclusive open popover` among `open`: skips `manual` popovers and stops at the first stacked one.
    private func nearestOpenPopover(of view: UIView, in open: [Stacked]) -> Stacked? {
        ancestors(of: view).lazy.compactMap { v in open.first { $0.node === v } }.first
    }

    /// Direct stacked open popover ancestors of `pop` / `source` in `open`.
    private func directOpenAncestors(of pop: NodeView, source: NodeView?, in open: [Stacked]) -> [Stacked] {
        var out: [Stacked] = []
        if let parent = presenter?.listenerParent(of: pop),
           let anc = nearestOpenPopover(of: parent, in: open), anc.node !== pop {
            out.append(anc)
        }
        if let source, let anc = nearestOpenPopover(of: source, in: open), anc.node !== pop,
           !out.contains(where: { $0.node === anc.node }) {
            out.append(anc)
        }
        return out
    }

    /// Whether `.hint`-stack member `childID` is nested under `.auto`-stack member `ancestorID`
    /// along direct open ancestors within `.hint`, never walking past an `.auto` popover or through
    /// a `manual` popover's invoker.
    func isNested(_ childID: UInt32, in ancestorID: UInt32, open: [Stacked]) -> Bool {
        guard let child = open.first(where: { $0.node.id == childID }) else { return false }
        var queue = [child], seen: Set<UInt32> = [childID], index = 0
        while index < queue.count, index <= open.count {
            let current = queue[index]; index += 1
            for anc in directOpenAncestors(of: current.node, source: current.source, in: open) {
                if anc.node.id == ancestorID { return true }
                if anc.stack == .hint, seen.insert(anc.node.id).inserted { queue.append(anc) }
            }
        }
        return false
    }

    func closeByIDs(_ ids: [UInt32]) {
        for id in ids {
            if agentOpen[id] != nil {
                dropEntry(id)
            } else if barMenu?.popover?.id == id {
                barMenuClosed(dismissing: true, closeDependents: false)
            }
        }
    }

    /// Closes popovers stacked above `id` (or `.hint` entries nested under it), while `id` is still in `stacked()`.
    func dropDependents(of id: UInt32) {
        let open = stacked()
        let deps = PopoverStacks.closeDependents(of: id, in: stackItems(open), nestedIn: { self.isNested($0, in: $1, open: open) })
        closeByIDs(deps)
    }

    /// HTML's `show popover` close loop: closes what showing `pop` closes one entry at a time,
    /// revalidating `pop` and its kind after each close in case a blur handler mutated popovers.
    func prepareShow(_ pop: NodeView, kind: PopoverKind, source: NodeView?, name: String? = nil, allowInert: Bool = false) -> SettledShow? {
        let popRef = NodeRef(wrappedValue: pop)
        var expectedTail: [UInt32]?
        var extraRounds = 0
        let stepLimit = stacked(aboveModalOnly: true).count + Self.showPlanRounds * 4 + 1
        for _ in 0..<stepLimit {
            guard popRef.wrappedValue === pop, live(pop), name.map({ pop.props["id"] == $0 }) ?? true,
                  pop.popoverKind == kind, allowInert || !pop.inert, agentOpen[pop.id] == nil else { return nil }
            let liveSource = source.flatMap { live($0) ? $0 : nil }
            let open = stacked(aboveModalOnly: true)
            let direct = Set(directOpenAncestors(of: pop, source: liveSource, in: open).map(\.node.id))
            let plan = PopoverStacks.showPlan(kind: kind, open: stackItems(open), isAncestor: { direct.contains($0) },
                                              nestedIn: { self.isNested($0, in: $1, open: open) })
            if let first = plan.close.first {
                if let tail = expectedTail, plan.close != tail {
                    extraRounds += 1
                    if extraRounds >= Self.showPlanRounds { break }
                }
                expectedTail = Array(plan.close.dropFirst())
                closeByIDs([first])
            } else {
                return SettledShow(stack: plan.stack, ancestor: plan.ancestor)
            }
        }
        presenter?.session?.log("popover \(name ?? pop.props["id"] ?? "\(pop.id)") refused: what its showing closed opened other popovers \(Self.showPlanRounds) times")
        return nil
    }

    /// HTML's `topmost clicked popover` over `open` (`.hint` above `.auto`, later opening order higher),
    /// matching inclusive ancestor popovers, eligible invoker buttons, and bar items.
    private func topmostClickedPopover(_ touched: UIView, touchedNodes: [NodeView], inBar: Bool, in open: [Stacked]) -> UInt32? {
        let clicked = nearestOpenPopover(of: touched, in: open)
        var targeted: Stacked?
        for node in touchedNodes {
            guard eligible(node) || eligible(node, inBar: true),
                  let target = presenter?.invocation(of: node)?.target,
                  let hit = open.first(where: { $0.node === target }) else { continue }
            targeted = hit
            break
        }
        if targeted == nil, inBar {
            for item in open.reversed() {
                guard let source = item.source,
                      case .success(let (bar, rect))? = presenter?.navigation.barItem(source),
                      rect.contains(touched.convert(CGPoint(x: touched.bounds.midX, y: touched.bounds.midY), to: bar)) else { continue }
                targeted = item
                break
            }
        }
        func rank(_ item: Stacked?) -> Int {
            guard let item else { return -1 }
            let same = open.filter { $0.stack == item.stack }
            guard let index = same.firstIndex(where: { $0.node === item.node }) else { return -1 }
            return item.stack == .hint ? open.count + index : index
        }
        return (rank(clicked) > rank(targeted) ? clicked : targeted)?.node.id
    }

    /// Light-dismisses open stacked popovers above the front modal using HTML's `hide all popovers until`.
    func lightDismissStacked(_ touched: UIView, touchedNodes: [NodeView], inBar: Bool) {
        let open = stacked(aboveModalOnly: true)
        if !open.isEmpty {
            let endpoint = topmostClickedPopover(touched, touchedNodes: touchedNodes, inBar: inBar, in: open)
            let ids = PopoverStacks.hideAllUntil(endpoint, in: stackItems(open), nestedIn: { self.isNested($0, in: $1, open: open) })
            closeByIDs(ids)
        }
        // UIKit's bar menu is outside Exact's views and dismisses on any touch that reaches the app; sync manual bar menus too.
        barMenuClosed()
    }

    /// Hardware Escape / agent `back`: dismisses the topmost stacked (`auto` or `hint`) popover above the front modal.
    func dismissPopover() -> Bool {
        guard let top = stacked(aboveModalOnly: true).last else { return false }
        if agentOpen[top.node.id] != nil {
            drop(top.node.id)
        } else if barMenu?.popover?.id == top.node.id {
            barMenuClosed(dismissing: true)
        } else {
            return false
        }
        return true
    }
}
#endif
