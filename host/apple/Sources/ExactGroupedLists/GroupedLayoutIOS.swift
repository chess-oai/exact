import ExactKit
#if os(iOS) || os(tvOS)
import UIKit

/// A grouped list's layout: UIKit's list layout, keeping the height each row and header gave at each width it was
/// measured at, as UIKit's table keeps its rows'. UIKit's list layout drops every height its cells gave at a change of
/// its width or a whole invalidation and lays the list out again from its estimate: on the iPhone Duo simulator (iOS
/// 27.1), 60 rows of 80 points, 4,855 points of content, were 3,427 after either, and the offset at the end moved from
/// 4,355 to 2,737, where a hand-built table keeps its offset and its content's height. While a scene is in the
/// background UIKit lays it out at other widths for the system's snapshots, so a list came back moved. The collection
/// gives the heights back in the pass that dropped them, and its offset with them
/// (`GroupedCollectionView.layoutSubviews`). A height answers only for the width it was measured at: a row whose text
/// wraps is taller in a narrower column, so at a width it was never measured at it takes UIKit's estimate until its
/// cell is measured, as a self-sizing cell is.
final class GroupedLayout: UICollectionViewCompositionalLayout {
    /// What an element shows: a row's id, or a section's id and its header's or footer's kind.
    enum Key: Hashable { case row(UInt32), section(UInt32, String) }
    /// The key of the element at `attributes`; nil for one the list does not know.
    var key: (UICollectionViewLayoutAttributes) -> Key? = { _ in nil }
    #if DEBUG
    var testWholeInvalidations = 0
    var testTargetedInvalidations = 0
    /// Every invalidation, UIKit's own included
    var testInvalidations = 0
    #endif
    /// Each element's heights, by the width it was measured at (`widthKey`)
    private var heights: [Key: [Int: CGFloat]] = [:]
    /// The count of heights past which those of elements the list no longer holds go.
    private var pruneAt = 256

    /// Each height a cell or header gives, whichever it is.
    override func shouldInvalidateLayout(forPreferredLayoutAttributes preferred: UICollectionViewLayoutAttributes,
                                         withOriginalAttributes original: UICollectionViewLayoutAttributes) -> Bool {
        if let key = key(preferred) {
            heights[key, default: [:]][Self.widthKey(preferred)] = preferred.size.height
            if heights.count > pruneAt { prune() }
        }
        return super.shouldInvalidateLayout(forPreferredLayoutAttributes: preferred, withOriginalAttributes: original)
    }

    private var invalidatingAll = false

    private func noteWholeInvalidation() {
        #if DEBUG
        testWholeInvalidations &+= 1
        #endif
        (collectionView as? GroupedCollectionView)?.heightsDropped()
    }

    override func invalidationContext(forBoundsChange newBounds: CGRect) -> UICollectionViewLayoutInvalidationContext {
        if let view = collectionView as? GroupedCollectionView, newBounds.width != view.bounds.width {
            view.heightsDropped()
        }
        return super.invalidationContext(forBoundsChange: newBounds)
    }

    override func invalidateLayout() {
        invalidatingAll = true
        defer { invalidatingAll = false }
        noteWholeInvalidation()
        super.invalidateLayout()
    }

    override func invalidateLayout(with context: UICollectionViewLayoutInvalidationContext) {
        #if DEBUG
        testInvalidations &+= 1
        #endif
        if context.invalidateEverything, !invalidatingAll {
            noteWholeInvalidation()
        }
        super.invalidateLayout(with: context)
    }

    /// Invalidates only the listed custom rows and custom section headers whose laid-out heights differ,
    /// using UIKit's preferred-attributes invalidation context so unchanged elements keep their heights.
    /// Pre-checks every target before applying any invalidation and returns false when an element has no
    /// positive height or layout attributes yet, or declines preferred-attribute invalidation.
    func invalidate(rows: [UInt32: CGFloat], headers: [UInt32: CGFloat], in source: GroupedSource) -> Bool {
        var rowTargets: [(IndexPath, CGFloat)] = []
        for (id, height) in rows {
            guard let path = source.indexPath(for: id) else { continue }
            guard height > 0, layoutAttributesForItem(at: path) != nil else { return false }
            rowTargets.append((path, height))
        }
        var headerTargets: [(IndexPath, CGFloat)] = []
        if !headers.isEmpty {
            let sections = source.snapshot().sectionIdentifiers
            for (sectionId, height) in headers {
                guard let index = sections.firstIndex(of: sectionId) else { continue }
                let path = IndexPath(item: 0, section: index)
                guard height > 0,
                      layoutAttributesForSupplementaryView(ofKind: UICollectionView.elementKindSectionHeader, at: path) != nil else {
                    return false
                }
                headerTargets.append((path, height))
            }
        }
        func apply(_ original: UICollectionViewLayoutAttributes, height: CGFloat) -> Bool {
            guard abs(original.size.height - height) > 0.25 else { return true }
            let preferred = original.copy() as! UICollectionViewLayoutAttributes
            preferred.size.height = height
            guard shouldInvalidateLayout(forPreferredLayoutAttributes: preferred, withOriginalAttributes: original) else { return false }
            #if DEBUG
            testTargetedInvalidations &+= 1
            #endif
            invalidateLayout(with: invalidationContext(forPreferredLayoutAttributes: preferred, withOriginalAttributes: original))
            return true
        }
        for (path, height) in rowTargets {
            guard let original = layoutAttributesForItem(at: path), apply(original, height: height) else { return false }
        }
        for (path, height) in headerTargets {
            guard let original = layoutAttributesForSupplementaryView(ofKind: UICollectionView.elementKindSectionHeader, at: path),
                  apply(original, height: height) else { return false }
        }
        return true
    }

    /// Gives back each kept height the laid-out elements no longer have at their width, as their cells give one
    /// (UIKit's own self-sizing invalidation), which UIKit takes for an element with no cell too; whether it gave any.
    /// An element never measured at its width keeps UIKit's estimate.
    func giveHeights() -> Bool {
        guard !heights.isEmpty else { return false }
        var gave = false
        each { original in
            guard let key = key(original), let height = heights[key]?[Self.widthKey(original)],
                  abs(original.size.height - height) > 0.25 else { return }
            let preferred = original.copy() as! UICollectionViewLayoutAttributes
            preferred.size.height = height
            // Asked first, as UIKit asks for a cell's: the layout takes the size there
            guard shouldInvalidateLayout(forPreferredLayoutAttributes: preferred, withOriginalAttributes: original) else { return }
            invalidateLayout(with: invalidationContext(forPreferredLayoutAttributes: preferred, withOriginalAttributes: original))
            gave = true
        }
        return gave
    }

    /// An element's width in quarter points, by which its heights are kept.
    private static func widthKey(_ attributes: UICollectionViewLayoutAttributes) -> Int {
        Int((attributes.size.width * 4).rounded())
    }

    /// The attributes of each row, header and footer the list holds.
    private func each(_ body: (UICollectionViewLayoutAttributes) -> Void) {
        guard let view = collectionView else { return }
        for section in 0..<view.numberOfSections {
            let first = IndexPath(item: 0, section: section)
            for kind in [UICollectionView.elementKindSectionHeader, UICollectionView.elementKindSectionFooter] {
                layoutAttributesForSupplementaryView(ofKind: kind, at: first).map(body)
            }
            for item in 0..<view.numberOfItems(inSection: section) {
                layoutAttributesForItem(at: IndexPath(item: item, section: section)).map(body)
            }
        }
    }

    /// Only the heights of elements the list holds, each kept once more before the next pruning.
    private func prune() {
        var held = Set<Key>()
        each { key($0).map { held.insert($0) } }
        heights = heights.filter { held.contains($0.key) }
        pruneAt = max(256, 2 * heights.count)
    }
}

extension GroupedListView {
    /// What the element at `attributes` shows, by which its layout keeps its height (`GroupedLayout`).
    func heightKey(_ attributes: UICollectionViewLayoutAttributes) -> GroupedLayout.Key? {
        switch attributes.representedElementCategory {
        case .cell:
            return source.itemIdentifier(for: attributes.indexPath).map { .row($0) }
        case .supplementaryView:
            guard let kind = attributes.representedElementKind, let section = source.sectionIdentifier(for: attributes.indexPath.section) else { return nil }
            return .section(section, kind)
        default:
            return nil
        }
    }

    /// Drops pending row or header height invalidations that UIKit's current layout has already adopted.
    func pruneSettledResizes() {
        if !resizedRows.isEmpty {
            resizedRows = resizedRows.filter { entry in
                guard let path = source.indexPath(for: entry.key),
                      let current = collection.layoutAttributesForItem(at: path)?.size.height else { return true }
                return abs(current - entry.value) > 0.25
            }
        }
        if !resizedHeaders.isEmpty {
            let sections = source.snapshot().sectionIdentifiers
            resizedHeaders = resizedHeaders.filter { entry in
                guard let index = sections.firstIndex(of: entry.key),
                      let current = collection.layoutAttributesForSupplementaryElement(
                          ofKind: UICollectionView.elementKindSectionHeader,
                          at: IndexPath(item: 0, section: index))?.size.height else { return true }
                return abs(current - entry.value) > 0.25
            }
        }
    }

    /// Applies pending layout invalidations: whole invalidation for padding, separator moves, or
    /// `forceWhole`, else targeted preferred-attribute invalidations for resized custom rows/headers.
    func invalidateResized(forceWhole: Bool = false) {
        if needsLayoutInvalidation || (forceWhole && resized) {
            needsLayoutInvalidation = false
            resizedRows.removeAll()
            resizedHeaders.removeAll()
            collection.collectionViewLayout.invalidateLayout()
            return
        }
        guard !resizedRows.isEmpty || !resizedHeaders.isEmpty else { return }
        let rows = resizedRows, headers = resizedHeaders
        resizedRows.removeAll()
        resizedHeaders.removeAll()
        let applied = (collection.collectionViewLayout as? GroupedLayout)?.invalidate(rows: rows, headers: headers, in: source) ?? false
        if !applied { collection.collectionViewLayout.invalidateLayout() }
    }
}

/// The list's data, and its section index: each lettered section's title, read against the sections UIKit has, which it
/// asks about before and after a snapshot is applied. No index unless every section from the first with a title on has
/// one, and every section has a row.
final class GroupedSource: UICollectionViewDiffableDataSource<UInt32, UInt32> {
    var titles: [UInt32: String] = [:]
    /// How many sections stand above the first titled one.
    private func lead(_ shown: NSDiffableDataSourceSnapshot<UInt32, UInt32>) -> Int {
        shown.sectionIdentifiers.firstIndex { titles[$0] != nil } ?? shown.numberOfSections
    }
    override func indexTitles(for collectionView: UICollectionView) -> [String]? {
        let shown = snapshot(), lead = lead(shown)
        let all = shown.sectionIdentifiers.dropFirst(lead).compactMap { titles[$0] }
        let full = shown.sectionIdentifiers.allSatisfy { shown.numberOfItems(inSection: $0) > 0 }
        return all.count > 1 && all.count == shown.numberOfSections - lead && full ? all : nil
    }
    override func collectionView(_ collectionView: UICollectionView, indexPathForIndexTitle title: String, at index: Int) -> IndexPath {
        IndexPath(item: 0, section: lead(snapshot()) + index)
    }
}
#endif
