// The agent's drag from another app over a window: `tap <target> drop`,
// `dragenter` and `dragleave` (LLP 1094.001, LLP 1094.002 D6).
#if os(macOS) && EXACT_AGENT
import AppKit

extension Agent {
    /// `tap <target> drop [<path…>] [--item <mime>=<val>] [--text "…"] [--url "…"]` and
    /// `dragenter` alike: the drag another app would bring to the window point `p` over `v`,
    /// through the same routing, minting and events: the node that takes the drop hears no
    /// `dragleave`. The other nodes at the release hear their leaves afterward.
    /// `tap` ends a held drag on `dragleave`. Nil for any other tap.
    func fileDragTap(_ req: [String: Any], _ v: NodeView, at p: NSPoint, in win: NSWindow, reply at: [Double]) -> [String: Any]? {
        let text = req["text"] as? String ?? "", url = req["url"] as? String ?? ""
        // Keep each entry in its place, valid or not, as a native item whose value fails validation keeps its index (LLP 1094.002 D1)
        guard let rawItems = (req["items"] ?? [[String: Any]]()) as? [[String: Any]] else {
            return ["malformed": true, "error": "items is a list of type and value pairs"]
        }
        let customEntries: [(type: String, data: String)] = rawItems.compactMap { entry in
            guard let ty = entry["type"] as? String, let data = entry["data"] as? String else { return nil }
            return (ty, data)
        }
        guard customEntries.count == rawItems.count else { return ["malformed": true, "error": "each --item needs a type and a value"] }
        guard let dragged = req["dragenter"] as? [String] ?? req["drop"] as? [String] else { return nil }
        // A released path that names nothing is the test's mistake, which no target refused (LLP 1094.002 D6)
        if let missing = (req["drop"] as? [String])?.first(where: { !FileManager.default.fileExists(atPath: $0) }) {
            return ["error": "drop: \(missing) names no file or folder"]
        }
        // A drag lands on what the window hits at the point: nothing outside it, and a view over the target, which the
        // test did not aim at, takes it, as iOS refuses (LLP 1094.002 D6)
        let aim = { () -> (NSView?, [String: Any]?) in
            guard let hit = FileDrag.hit(at: p, in: win) else {
                return (nil, ["error": "view \(v.id): its point is outside the window, where no drag reaches; scroll it into view first"])
            }
            if hit !== v, !hit.isDescendant(of: v) { return (nil, ["error": "view \(v.id) is covered at that point: a drag there reaches what is over it"]) }
            return (hit, nil)
        }
        var (aimed, missed) = aim()
        if let missed { return missed }
        let payload = DragAccept.agentOffer(paths: dragged, text: text, url: url, items: customEntries)
        if let held = FileDrag.agentPayload, held != payload {
            let renewals = v.renewals
            FileDrag.ended()
            // The held drag's leaves can change what the point hits, or rebind the view to another node, so the new
            // offer aims again at the same mount
            session.presenter.settlePump()
            guard session.presenter.views[v.id] === v, v.renewals == renewals else {
                return ["error": "view \(v.id) was replaced as the held drag left it"]
            }
            (aimed, missed) = aim()
            if let missed { return missed }
        }
        guard let hit = aimed else { return ["error": "view \(v.id) is not on screen"] }

        var offerItems: [DragAccept.OfferItem] = []
        for path in dragged {
            let files = FileDrag.PhysicalItemFiles(url: URL(fileURLWithPath: path))
            offerItems.append(DragAccept.OfferItem(hasFile: true, fileMimes: files.fileMimes, fileName: files.knownName))
        }
        if !text.isEmpty || !url.isEmpty {
            offerItems.append(DragAccept.OfferItem(hasText: !text.isEmpty, hasUrl: !url.isEmpty))
        }
        let customBase = offerItems.count
        for (idx, entry) in customEntries.enumerated() {
            let advertised = customBase + idx < DragAccept.maxDropCustomItems && DragAccept.isValidCustomType(entry.type)
            offerItems.append(DragAccept.OfferItem(customTypes: advertised ? [entry.type] : []))
        }
        let syntheticOffer = FileDrag.Offer(
            items: offerItems,
            carries: !dragged.isEmpty || !text.isEmpty || !url.isEmpty || !customEntries.isEmpty,
            hasFiles: !dragged.isEmpty,
            copy: true,
            localProvenance: false
        )

        if let paths = req["dragenter"] as? [String] {
            guard !paths.isEmpty || !text.isEmpty || !url.isEmpty || !customEntries.isEmpty else {
                return ["malformed": true, "error": "dragenter: expected the dragged paths, --item, --text or --url"]
            }
            FileDrag.agentHover(at: p, in: win, offer: syntheticOffer, owner: session.presenter)
            FileDrag.agentPayload = payload
            session.presenter.settlePump()
            return ["tapped": Int(v.id), "at": at, "dragenter": paths.count, "delivery": "presenter"]
        }
        guard let paths = req["drop"] as? [String] else { return nil }
        guard !paths.isEmpty || !text.isEmpty || !url.isEmpty || !customEntries.isEmpty else {
            return ["malformed": true, "error": "drop: expected the dropped paths, --item, --text or --url"]
        }
        let node = NodeView.dropTarget(hit)
        let field = FileDrag.fieldView(for: hit)
        let parsed = node.map { DragAccept.rule(of: $0.props) } ?? (.omitted, [], [])
        let fieldKeeps: Bool
        if let field, let node, node.textArea !== field && node.field !== field {
            switch parsed.rule {
            case .omitted: fieldKeeps = paths.isEmpty
            case .none: fieldKeeps = true
            case .tokens: fieldKeeps = !syntheticOffer.matchesFilesOrCustom(rule: parsed.rule, reject: parsed.reject)
            }
        } else {
            fieldKeeps = false
        }
        let accepts = node != nil && !fieldKeeps && syntheticOffer.accepts(rule: parsed.rule, reject: parsed.reject)
        guard let node, accepts else {
            FileDrag.agentOfferForRelease(syntheticOffer)
            let rel = FileDrag.agentRelease(at: p, in: win, owner: session.presenter)
            if !rel.crossingLeaves.isEmpty { FileDrag.leave(rel.crossingLeaves) }
            FileDrag.ended(records: rel.records)
            if fieldKeeps {
                return ["error": "drop: the field under the point inserts text and links itself (LLP 1094.001 D2), which the agent's drop does not: drop on the node's own box, or declare `drop` on the field"]
            }
            // The target found before the release's leaves ran, which can disable it
            if node == nil {
                return ["error": "view \(v.id) takes no drop: nothing under it declares `drop`"]
            }
            return ["error": "drop: refused: target refused the drag", "refused": true]
        }
        let line = node.dragLine(p), id = node.id, renewals = node.renewals
        FileDrag.agentOfferForRelease(syntheticOffer)
        let rel = FileDrag.agentRelease(at: p, in: win, owner: session.presenter)
        let (chainLeaves, takerLeave) = FileDrag.claim(node, records: rel.records, point: p, typesJSON: syntheticOffer.typesJSON)
        let live = node.presenter?.views[id] === node && node.renewals == renewals && node.handlers.contains("drop") && !node.inert && !node.disabled
        let filteredURLs = live && parsed.rule.allowsAnyFile
            ? paths.compactMap { FileDrag.acceptedFileURL(URL(fileURLWithPath: $0), rule: parsed.rule) }
            : []
        let outText = (live && parsed.rule.allowsText) ? text : ""
        let outUrl = (live && parsed.rule.allowsUrl) ? url : ""
        let decoded: [DragAccept.DecodedCustomItem] = (live && parsed.rule.acceptsCustom)
            ? customEntries.enumerated().compactMap { idx, entry in
                let physical = customBase + idx
                guard physical < DragAccept.maxDropCustomItems, DragAccept.isValidCustomType(entry.type),
                      let winner = parsed.rule.winningCustomType(from: [entry.type]) else { return nil }
                guard DragAccept.isValidCustomData(entry.data) else { session.log("drop: custom item \(physical) (\(winner)) exceeds 64 KiB"); return nil }
                return DragAccept.DecodedCustomItem(index: physical, customType: winner, data: entry.data)
            }
            : []
        if live, parsed.rule.acceptsCustom, offerItems.count > DragAccept.maxDropCustomItems {
            session.log("drop: skipped \(offerItems.count - DragAccept.maxDropCustomItems) custom items past the \(DragAccept.maxDropCustomItems)-item limit")
        }
        let (admittedItems, skippedBudget) = DragAccept.filterAndBudgetCustomItems(decoded, reject: parsed.reject)
        if skippedBudget > 0 { session.log("drop: skipped \(skippedBudget) custom items past the 1 MiB limit") }
        var taken: Bool?
        let settled: (Bool) -> Void = { delivered in
            taken = delivered
            FileDrag.leave(rel.crossingLeaves.filter { $0.node !== node } + chainLeaves)
            if !delivered, let takerLeave { FileDrag.leave([takerLeave]) }
        }
        if live { node.drop(filteredURLs, text: outText, url: outUrl, types: syntheticOffer.types, items: admittedItems, line: line, settled: settled) }
        else { settled(false) }
        // A drop waiting for the batch being applied is taken as the presenter's other waiting events are
        let ok = live && taken != false
        session.presenter.settlePump()
        guard ok else { return ["error": "drop: refused: no accepted items survived filtering", "refused": true] }
        return ["tapped": Int(node.id), "at": at, "drop": paths.count, "delivery": "presenter"]
    }
}
#endif
