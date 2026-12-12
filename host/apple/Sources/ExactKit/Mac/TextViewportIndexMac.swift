#if os(macOS)
import AppKit

/// Paragraph geometry in each scroll document's own coordinates. A scroll
/// changes the query rectangle, never the index. Layout/structure changes
/// discard it. Selection and copy keep their complete document order.
/// @ref LLP 1033 (long documents), LLP 1010 (native scrolling)
struct TextViewportIndex {
    private struct Entry {
        let node: NodeView
        let rect: NSRect
        var bottom: CGFloat
    }
    private struct Group {
        let document: NSView
        var entries: [Entry]
    }
    private var groups: [Group] = []

    package init(_ paragraphs: [NodeView]) {
        var positions: [ObjectIdentifier: Int] = [:]
        for node in paragraphs {
            // A paragraph outside every scroll view (a heading over a split's
            // detail pane, a popover's text) is in view wherever its window
            // is: its window's content view stands in as its document.
            guard let document = node.enclosingScrollView?.documentView ?? node.window?.contentView else { continue }
            let key = ObjectIdentifier(document)
            let index = positions[key] ?? groups.count
            if index == groups.count { positions[key] = index; groups.append(Group(document: document, entries: [])) }
            let rect = node.convert(node.bounds, to: document)
            groups[index].entries.append(Entry(node: node, rect: rect, bottom: rect.maxY))
        }
        for i in groups.indices {
            groups[i].entries.sort { $0.rect.minY < $1.rect.minY }
            var bottom = -CGFloat.infinity
            for j in groups[i].entries.indices {
                bottom = max(bottom, groups[i].entries[j].rect.maxY)
                groups[i].entries[j].bottom = bottom
            }
        }
    }

    /// Paragraphs within `reach`, nearest each scroll document's visible rect
    /// first. A tall distant paragraph must not delay a short imminent one.
    func candidates(reach: CGFloat = 0) -> [(distance: CGFloat, node: NodeView)] {
        var result: [(distance: CGFloat, node: NodeView)] = []
        for group in groups {
            let shown = group.document.visibleRect
            guard !shown.isEmpty else { continue }
            let visible = shown.insetBy(dx: -reach, dy: -reach)
            // Prefix maxima include tall/overlapping paragraphs that start
            // before the viewport. Binary-searching only minY loses them.
            var lo = 0, hi = group.entries.count
            while lo < hi {
                let mid = lo + (hi - lo) / 2
                if group.entries[mid].bottom <= visible.minY { lo = mid + 1 }
                else { hi = mid }
            }
            var index = lo
            while index < group.entries.count && group.entries[index].rect.minY < visible.maxY {
                let entry = group.entries[index]
                if entry.rect.intersects(visible) {
                    let dx = max(0, shown.minX - entry.rect.maxX, entry.rect.minX - shown.maxX)
                    let dy = max(0, shown.minY - entry.rect.maxY, entry.rect.minY - shown.maxY)
                    result.append((max(dx, dy), entry.node))
                }
                index += 1
            }
        }
        result.sort {
            $0.distance == $1.distance ? $0.node.id < $1.node.id : $0.distance < $1.distance
        }
        return result
    }
}

extension Presenter {
    /// Fast path for `refreshVisibleText` when no banded paragraphs or region
    /// readers exist and only a small set of paragraphs (`textWorkOwed`) may
    /// need rasterization or band admission. Avoids walking every view in the
    /// document (`selection.shownParagraphs`) and rebuilding `TextViewportIndex`.
    /// Returns `nil` to fall back to the full viewport-index pass.
    func refreshOwedText(limit: Int?, inScrollCallback: Bool) -> Bool? {
        guard !textWorkNeedsScan, visibleText.isEmpty,
              session?.text.readerParagraphs.isEmpty != false,
              textWorkOwed.count <= 24 else { return nil }
        guard !textWorkOwed.isEmpty else { return false }
        var live: [NodeView] = []
        var drop: [UInt32] = []
        live.reserveCapacity(textWorkOwed.count)
        for id in textWorkOwed {
            guard let node = views[id], node.isParagraph, !node.held else { drop.append(id); continue }
            guard !node.isHiddenOrHasHiddenAncestor else { continue }
            guard node.needsTextRaster else { drop.append(id); continue }
            if !node.rastersText && node.readerParagraph == nil && node.textIsSmall && node.canvasAbove == nil && node.hasLayoutBox {
                drop.append(id)
                continue
            }
            live.append(node)
        }
        for id in drop { textWorkOwed.remove(id) }
        guard !live.isEmpty else { return false }
        let ranked = TextViewportIndex(live).candidates(reach: Self.textRasterReach)
        guard !ranked.isEmpty else { return false }
        let candidates = ranked.map(\.node)
        let replacementsDeferred = !inScrollCallback && textRasters.replaceVisible(candidates, wait: sliceBudget)
        var rastersDeferred = false
        var rasters: [NodeView] = []
        var bandWaiting: [(CGFloat, NodeView)] = []
        for (distance, node) in ranked {
            guard node.needsTextRaster else { textWorkOwed.remove(node.id); continue }
            if node.rastersText {
                if textIsVisible(node) {
                    if inScrollCallback {
                        node.needsDisplay = true
                        rastersDeferred = true
                    } else {
                        textRasters.ensure(node, urgent: true)
                        if !node.needsTextRaster { textWorkOwed.remove(node.id) }
                    }
                } else {
                    rasters.append(node)
                }
            } else if distance < Self.textBandSlack && node.readerParagraph == nil && !node.textIsSmall {
                let want = textBand(node, reach: Self.textBandSlack)
                guard !want.isEmpty else { continue }
                let shown = textBand(node, reach: 0)
                if !shown.isEmpty {
                    visibleText[node.id] = admit(node, after: nil)
                } else {
                    bandWaiting.append((want.height * want.width, node))
                }
            }
        }
        var rasterBudget = limit.map { $0 == 0 ? 0 : Self.textRastersPerSlice } ?? rasters.count
        for node in rasters {
            guard rasterBudget > 0 else { rastersDeferred = true; break }
            if textRasters.ensure(node, urgent: false) {
                rasterBudget -= 1
                if !node.needsTextRaster { textWorkOwed.remove(node.id) }
            }
        }
        var left = limit ?? bandWaiting.count
        var deferred = false
        bandWaiting.sort { $0.0 > $1.0 }
        for (_, node) in bandWaiting {
            guard left > 0 else { deferred = true; break }
            left -= 1
            visibleText[node.id] = admit(node, after: nil)
        }
        return deferred || rastersDeferred || replacementsDeferred
    }
}
#endif
