// A painted popover sized in its position-area option's region (LLP 1021
// D2), as Chrome sizes the box: the iOS lift's and the Mac's painted
// popovers, each placed by `PositionArea.place` with the kernel measuring
// every option (`Runtime.measureBlock`) and told the region it chose.
import CoreGraphics
import Foundation
#if os(macOS)
import AppKit
#else
import UIKit
#endif

extension Presenter {
    /// Native region publications omit top-layer subtrees. Their ordinary
    /// views keep the authored parent as their home for lifting and dismissal.
    func regionPopoverChildren(_ ids: [UInt32], of parent: NodeView) -> [UInt32] {
        let hosted = chrome.popovers(forParent: parent.id)
        guard !hosted.isEmpty else { return ids }
        let existing = Set(ids)
        let extra = hosted.filter { !existing.contains($0) && views[$0] != nil }.sorted()
        return extra.isEmpty ? ids : ids + extra
    }

    func attachRegionPopovers() {
        let hosted = chrome.regionPopoverIDs
        guard !hosted.isEmpty else { return }
        for id in hosted.sorted() {
            guard let pop = views[id],
                  let parentID = pop.props["popoverParent"].flatMap(UInt32.init),
                  let parent = views[parentID] else { continue }
            #if os(macOS)
            if menus.owns(pop) { continue }
            #else
            if menus.lifted(pop) { continue }
            #endif
            let container = parent.container
            if pop.superview !== container { container.addSubview(pop) }
        }
    }

    /// Where painted popover `pop` goes, against `anchor` in `bounds`: each
    /// option measured in its region by the kernel, what the kernel laid out
    /// (`laid`) standing in where it can't measure; the chosen region is told
    /// as its block (`told` keeps what was).
    func placePainted(_ pop: NodeView, laid: CGSize, anchor: CGRect, scroll: CGPoint, pageScroll: CGPoint, overflow: PositionArea.Overflow,
                      history: inout PositionArea.History, told: inout HostBlock?, in layer: PlatformView, bounds: CGRect) -> PositionArea.Placement {
        if let at = placeAtInset(pop, laid: laid, told: &told, in: layer, bounds: bounds) { return at }
        let rtl = documentDirection == "rtl", id = pop.id
        let placed = PositionArea.painted(pop, rtl: rtl), margins = PositionArea.margins(of: pop)
        let authored = PositionArea.authoredKey(pop)
        // An authored `none` is no area: the viewport its top layer implies,
        // and D2's default placement held inside it, as before regions.
        if placed.area == "none" {
            tellRegion(id, nil, told: &told)
            let origin = PositionArea.origin("none", authored: authored, anchor: anchor, size: laid, margins: margins, fallbacks: placed.fallbacks,
                                             overflow: overflow, rtl: rtl, history: &history, in: bounds)
            return PositionArea.Placement(origin: origin, size: laid, region: bounds)
        }
        let at = PositionArea.place(placed.area, authored: authored, anchor: anchor, margins: margins, fallbacks: placed.fallbacks,
                                    overflow: overflow, rtl: rtl, scroll: scroll, pageScroll: pageScroll, history: &history, in: bounds) { region, tactic in
            guard let session = self.session else { return PositionArea.Measured(size: laid, margins: margins) }
            let stamp = session.runtime.layoutStamp()
            return self.regionMeasures.measured(id, region, tactic: tactic, batch: session.appliedBatches, stamp: stamp) {
                session.runtime.measureBlock(id, in: .region(region, tactic: tactic))?.box
            } ?? PositionArea.Measured(size: laid, margins: margins)
        }
        tellRegion(id, .region(at.region.size, tactic: at.tactic), told: &told)
        return at
    }

    /// Where painted popover `pop` goes when its author wrote `left` or `top`
    /// (LLP 1021 D2): at that point of the viewport, in `layer`, the other
    /// way from it where it does not fit (`PositionArea.at`), sized in the
    /// viewport its top layer implies, as CSS sizes a box with no area. Nil
    /// when it wrote neither.
    func placeAtInset(_ pop: NodeView, laid: CGSize, told: inout HostBlock?, in layer: PlatformView, bounds: CGRect) -> PositionArea.Placement? {
        guard let inset = PositionArea.inset(of: pop, viewport: clientSize) else { return nil }
        tellRegion(pop.id, nil, told: &told)
        let origin = PositionArea.at(point(fromClient: inset, in: layer), size: laid, in: bounds)
        return PositionArea.Placement(origin: origin, size: laid, region: bounds)
    }

    /// How far the scrollers between `anchor` and `layer` are scrolled,
    /// summed, as a scroll down is positive: what CSS remembers of an
    /// anchor's scroll (`PositionArea.place`). A scroller that holds the
    /// layer further down moves both, so it is not counted; one the layer is
    /// mounted in directly keeps the layer over its bounds as it scrolls
    /// (iOS's `PopoverLayer.mount`), so the anchor moves past it and it is.
    func anchorScroll(_ anchor: PlatformView, outside layer: PlatformView) -> CGPoint {
        var sum = CGPoint.zero, at = anchor.superview
        while let view = at {
            #if os(macOS)
            if let clip = view as? NSClipView, !layer.isDescendant(of: clip) || layer.superview === clip {
                sum.x += clip.bounds.origin.x
                sum.y += clip.isFlipped ? clip.bounds.origin.y : -clip.bounds.origin.y
            }
            #else
            if let scroller = view as? UIScrollView, !layer.isDescendant(of: scroller) || layer.superview === scroller {
                // A side inset that comes or goes scrolls nothing
                sum.x += scroller.contentOffset.x + scroller.adjustedContentInset.left
                sum.y += scroller.contentOffset.y
            }
            #endif
            at = view.superview
        }
        return sum
    }

    /// The kernel told the region a painted popover is sized in (nil: back to
    /// the viewport its top layer implies): after the batch being applied, or
    /// on the next turn when none is, since a placement runs inside the menus'
    /// layout, which the batch's own layout would enter again. Queued through
    /// `ExactSession.whenIdle` so a block release from `BlockHost` during the
    /// same batch runs before the painted region that replaces it. The latest
    /// for a popover is what is told, once, however the waits interleave (a
    /// close's next turn and a reopening's batch end), and only to the view
    /// it was for: not to another the id names by then.
    func tellRegion(_ id: UInt32, _ block: HostBlock?, told: inout HostBlock?) {
        guard told != block else { return }
        told = block
        let view = views[id].map(ObjectIdentifier.init)
        let waiting = regionsUntold.updateValue((view, block), forKey: id) != nil
        if waiting { return }
        let tell = { [weak self] in
            guard let self, let pending = self.regionsUntold.removeValue(forKey: id) else { return }
            guard let session = self.session, let now = self.views[id], ObjectIdentifier(now) == pending.view else { return }
            session.applyUnlessEmpty(session.runtime.blocks([(id, pending.block)]))
        }
        let enqueue = { [weak self] in
            guard let self else { return }
            if let session = self.session {
                session.whenIdle(bound: true, tell, cancelled: { [weak self] in
                    if self?.regionsUntold[id]?.view == view { self?.regionsUntold.removeValue(forKey: id) }
                })
            } else {
                tell()
            }
        }
        #if os(macOS)
        let inBatch = isApplying
        #else
        let inBatch = applying
        #endif
        if inBatch { afterBatch(enqueue) } else { DispatchQueue.main.async(execute: enqueue) }
    }
}

extension PositionArea {
    /// Each popover's measures in its regions, kept until the next batch
    /// applies or the kernel's layout stamp moves (`Runtime.layoutStamp`: a
    /// commit that changed something, a layout, even one whose batch was
    /// empty): a placement runs on every menus layout, several while one
    /// popover opens, and what the kernel answers for a region stands until
    /// then. A refusal is not kept.
    struct MeasureCache {
        private struct Key: Hashable { let view: UInt32, width: CGFloat, height: CGFloat, tactic: HostBlock.Tactic }
        private var batch = -1, stamp: UInt64 = 0, kept: [Key: Measured] = [:]

        /// `view`'s measure in a region `region` big, asked of `measure` only
        /// when it hasn't been asked since the batch and stamp were these.
        mutating func measured(_ view: UInt32, _ region: CGSize, tactic: HostBlock.Tactic = .none, batch: Int, stamp: UInt64, _ measure: () -> Measured?) -> Measured? {
            if batch != self.batch || stamp != self.stamp { (self.batch, self.stamp, kept) = (batch, stamp, [:]) }
            let key = Key(view: view, width: region.width, height: region.height, tactic: tactic)
            if let known = kept[key] { return known }
            let answer = measure()
            if let answer { kept[key] = answer }
            return answer
        }
    }
}
