#if os(iOS) || os(tvOS)
import UIKit
import ExactKit
import ExactCore

/// Geometry belongs to a mounted row epoch. Reports keep these records until
/// a batch changes the row; acknowledgement belongs to the runner's snapshot.
final class CollectionRecords {
    struct Row {
        var epoch: UInt64
        var measurement: CollectionMeasurement?
        var cross: Double?
        var span: ClosedRange<CGFloat>?
        var dirty = true
        var spanDirty = true
        var pending = true
    }
    struct Run {
        var start: CGFloat, end: CGFloat
    }
    struct Coverage {
        var start: CGFloat, end: CGFloat
        var first: Bool, last: Bool
        var runs: [ClosedRange<CGFloat>]

        func covers(_ port: ClosedRange<CGFloat>) -> Bool {
            let start = first ? max(port.lowerBound, self.start) : port.lowerBound
            let end = last ? min(port.upperBound, self.end) : port.upperBound
            return start >= end || runs.contains { $0.lowerBound <= start + 0.5 && $0.upperBound >= end }
        }
    }
    struct Port: Equatable {
        var size: CGSize
        var insets: UIEdgeInsets
        var outset: UIEdgeInsets
        var through: UIEdgeInsets
    }
    var rows: [UInt32: Row] = [:]
    var measurements: [CollectionMeasurement] = []
    var unacknowledged: [CollectionMeasurement] = []
    var eligible: [CollectionMeasurement] = []
    var eligibleUnacknowledged: [CollectionMeasurement] = []
    var measurementCross: Double?
    var runs: [Run] = []
    var regular = true
    var mean: CGFloat = 0
    /// Geometric order determines coverage and padding, independently of row order.
    var coverage: Coverage?
    var origin: GridOrigin?
    var port: Port?
    var facts: CollectionFacts?
    var content = CGRect.zero
    var changed = true
    private var hasPending = false
    private var fixedPending = false
    private var portPending = false
    private(set) var measuredRows = 0
    private(set) var spanReads = 0

    func update(_ snapshot: CollectionSnapshot, entry: CollectionHost.Entry) {
        var kept: [UInt32: Row] = [:]
        kept.reserveCapacity(snapshot.rows.count)
        let sameAxis = snapshot.horizontal == entry.snapshot.horizontal
        let newer = snapshot.revision > entry.snapshot.revision
        for row in snapshot.rows {
            if let old = rows[row.view] {
                if old.epoch == row.epoch && sameAxis { kept[row.view] = old }
                else { kept[row.view] = Row(epoch: row.epoch); hasPending = true }
                if newer, let m = old.measurement, m.epoch == row.epoch,
                   !CollectionHost.acknowledges(row, m) { entry.owed = true }
            } else {
                kept[row.view] = Row(epoch: row.epoch); hasPending = true
                entry.rowsAdded += 1
            }
        }
        rows = kept
        fixedPending = !snapshot.fixed.isEmpty
        changed = true
    }

    func invalidateFixedCoverage() {
        fixedPending = true
        changed = true
        port = nil
    }

    func invalidate(_ id: UInt32, measurement: Bool = true, pending: Bool = true) {
        if rows[id] != nil {
            if measurement { rows[id]?.dirty = true }
            rows[id]?.spanDirty = true
            if pending { rows[id]?.pending = true; hasPending = true }
            changed = true
        }
        port = nil
    }

    func invalidatePort() {
        port = nil
        portPending = true
    }

    /// Reads during application cannot settle row or port geometry before
    /// the outer batch has applied all its ops.
    func endBatch() {
        if portPending { port = nil; portPending = false }
        fixedPending = false
        guard hasPending else { return }
        for id in rows.keys { rows[id]?.pending = false }
        hasPending = false
    }

    func refresh(_ snapshot: CollectionSnapshot, presenter: Presenter, scroll: UIScrollView) {
        guard changed else { return }
        measurementCross = nil
        measurements.removeAll(keepingCapacity: true)
        unacknowledged.removeAll(keepingCapacity: true)
        runs.removeAll(keepingCapacity: true)
        regular = true
        var previous: CGFloat?
        var incomplete = false
        var total: CGFloat = 0, count = 0
        for row in snapshot.rows {
            guard var record = rows[row.view] else { continue }
            if record.dirty {
                record.measurement = nil; record.cross = nil
                if let node = presenter.views[row.view] {
                    let bounds = node.layoutBounds
                    let size = Double(snapshot.horizontal ? bounds.width : bounds.height)
                    record.cross = Double(snapshot.horizontal ? bounds.height : bounds.width)
                    measuredRows += 1
                    var ancestor: UIView? = node
                    var hidden = false
                    // The list and its ancestors are checked once by geometry.
                    while let current = ancestor, current !== presenter.views[snapshot.view] {
                        if current.isHidden { hidden = true; break }
                        ancestor = current.superview
                    }
                    if !hidden, size.isFinite, size >= 0 {
                        record.measurement = CollectionMeasurement(view: row.view, epoch: row.epoch, size: size)
                    }
                }
                record.dirty = record.pending || presenter.views[row.view] == nil
                incomplete = incomplete || record.dirty
            }
            if record.spanDirty {
                record.span = nil
                if let node = presenter.views[row.view] {
                    let frame: CGRect
                    if let contentView = (scroll as? ScrollView)?.content, node.superview === contentView {
                        frame = node.placedFrame.offsetBy(dx: contentView.frame.minX - contentView.bounds.minX,
                                                          dy: contentView.frame.minY - contentView.bounds.minY)
                    } else {
                        frame = node.convert(node.laidOutBox, to: scroll)
                    }
                    record.span = snapshot.horizontal ? frame.minX...frame.maxX : frame.minY...frame.maxY
                    spanReads += 1
                }
                record.spanDirty = record.pending || presenter.views[row.view] == nil
                incomplete = incomplete || record.spanDirty
            }
            rows[row.view] = record
            if let m = record.measurement {
                measurements.append(m)
                if !CollectionHost.acknowledges(row, m) { unacknowledged.append(m) }
            }
            guard let span = record.span else { regular = false; continue }
            if let previous, span.lowerBound < previous { regular = false }
            previous = span.upperBound
            total += span.upperBound - span.lowerBound; count += 1
            if let last = runs.last, span.lowerBound <= last.end + 0.5 {
                runs[runs.count - 1].end = max(last.end, span.upperBound)
            } else {
                runs.append(Run(start: span.lowerBound, end: span.upperBound))
            }
        }
        mean = count > 0 ? total / CGFloat(count) : 0
        if regular && snapshot.fixed.isEmpty {
            if let head = runs.first, let tail = runs.last, let firstRow = snapshot.rows.first, let lastRow = snapshot.rows.last {
                var coverRuns: [ClosedRange<CGFloat>] = []
                coverRuns.reserveCapacity(runs.count)
                for r in runs { coverRuns.append(r.start...r.end) }
                coverage = Coverage(
                    start: head.start, end: tail.end,
                    first: firstRow.index == 0, last: lastRow.index == snapshot.count - 1,
                    runs: coverRuns)
            } else {
                coverage = nil
            }
        } else {
            var frames = snapshot.rows.compactMap { row -> (first: Bool, last: Bool, range: ClosedRange<CGFloat>)? in
                guard let span = rows[row.view]?.span else { return nil }
                return (row.index == 0, row.index == snapshot.count - 1, span)
            }
            if !snapshot.fixed.isEmpty {
                let origin = presenter.views[snapshot.view]?.laidOutContentBox().minY ?? 0
                frames += presenter.collections.fixedSpans(snapshot.view).map {
                    (first: $0.first, last: $0.last, range: (origin + CGFloat($0.start))...(origin + CGFloat($0.end)))
                }
            }
            frames.sort { $0.range.lowerBound < $1.range.lowerBound }
            coverage = nil
            if let head = frames.first, let tail = frames.last {
                var cover = Coverage(start: head.range.lowerBound, end: tail.range.upperBound,
                    first: head.first, last: tail.last, runs: [])
                for frame in frames {
                    if let last = cover.runs.last, frame.range.lowerBound <= last.upperBound + 0.5 {
                        cover.runs[cover.runs.count - 1] = last.lowerBound...max(last.upperBound, frame.range.upperBound)
                    } else { cover.runs.append(frame.range) }
                }
                coverage = cover
            }
        }
        changed = incomplete || fixedPending
        port = nil
    }
    /// How far the covered run at `edge` reaches toward `forward`'s end, and whether it reaches the list's end there.
    /// The run is the coverage's (`covers`), so the fixed lead and trail cover with the rows they adjoin.
    func reach(from edge: CGFloat, forward: Bool) -> (edge: CGFloat, end: Bool) {
        guard let coverage else { return (edge, false) }
        if forward {
            let start = coverage.first ? max(edge, coverage.start) : edge
            guard let run = coverage.runs.first(where: { $0.lowerBound <= start + 0.5 && $0.upperBound >= start }) else { return (edge, false) }
            return (run.upperBound, coverage.last && run.upperBound >= coverage.end - 0.5)
        }
        let start = coverage.last ? min(edge, coverage.end) : edge
        guard let run = coverage.runs.last(where: { $0.upperBound >= start - 0.5 && $0.lowerBound <= start }) else { return (edge, false) }
        return (run.lowerBound, coverage.first && run.lowerBound <= coverage.start + 0.5)
    }

}

extension CollectionHost {
    /// Frames carry intrinsic-size changes too. Structural changes can move a
    /// wrapper through a native container, so its converted span is read again.
    func invalidateRecords(_ batch: Batch) {
        guard !entries.isEmpty else { return }
        for op in batch.ops {
            let id = op.id
            if let entry = entries[id], !entry.snapshot.fixed.isEmpty {
                entry.records.invalidateFixedCoverage()
            }
            switch op.op {
            case .frame:
                if let listID = rowOwner[id], let entry = entries[listID], let row = entry.records.rows[id] {
                    let main = entry.snapshot.horizontal ? op.w : op.h
                    let cross = entry.snapshot.horizontal ? op.h : op.w
                    let resized = row.measurement?.size != main || row.cross != cross
                    entry.records.invalidate(id, measurement: resized)
                }
                entries[id]?.records.invalidatePort()
            case .create, .style, .props, .present, .renew, .destroy:
                if let listID = rowOwner[id], let entry = entries[listID], entry.records.rows[id] != nil {
                    entry.records.invalidate(id)
                }
                entries[id]?.records.invalidatePort()
            case .roots:
                for entry in entries.values {
                    if !entry.snapshot.fixed.isEmpty { entry.records.invalidateFixedCoverage() }
                    for row in entry.records.rows.keys { entry.records.invalidate(row, measurement: false) }
                }
            case .children:
                if let entry = entries[id] {
                    if !entry.snapshot.fixed.isEmpty { entry.records.invalidateFixedCoverage() }
                    for row in entry.records.rows.keys { entry.records.invalidate(row, measurement: false) }
                } else if let listID = rowOwner[id], let entry = entries[listID], entry.records.rows[id] != nil {
                    entry.records.invalidate(id)
                }
            case .content, .fieldContent:
                entries[id]?.records.invalidatePort()
            default: break
            }
        }
    }

    /// Fast invalidation for pure `.present` batches (no nested loops and no latched pending flags).
    package func invalidatePresent(_ batch: Batch) {
        guard !entries.isEmpty else { return }
        for op in batch.ops {
            let id = op.id
            if let listID = rowOwner[id], let entry = entries[listID], entry.records.rows[id] != nil {
                entry.records.invalidate(id, measurement: true, pending: false)
            }
            if let entry = entries[id] {
                if !entry.snapshot.fixed.isEmpty { entry.records.changed = true }
                entry.records.port = nil
            }
        }
    }

    func rowRecords(_ id: UInt32) -> CollectionRecords? {
        guard let entry = entries[id], let presenter, let node = presenter.views[id], let scroll = node.scroll else { return nil }
        let origin = node.grid == nil ? nil : node.contentGridOrigin
        if entry.records.origin != origin {
            for row in entry.records.rows.keys { entry.records.invalidate(row, measurement: false, pending: false) }
            entry.records.origin = origin
        }
        entry.records.refresh(entry.snapshot, presenter: presenter, scroll: scroll)
        return entry.records
    }

    func measurements(_ id: UInt32, cross: Double) -> [CollectionMeasurement] {
        guard let records = rowRecords(id) else { return [] }
        if records.measurementCross != cross {
            records.eligible = records.measurements.filter { records.rows[$0.view]?.cross == cross }
            records.eligibleUnacknowledged = records.unacknowledged.filter { records.rows[$0.view]?.cross == cross }
            records.measurementCross = cross
        }
        return records.eligible
    }
}
#endif
