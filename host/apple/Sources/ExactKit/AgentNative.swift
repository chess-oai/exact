// @ref LLP 1080.001 — the two inspection forms of `layout`, the part both
// Apple presenters share: the request's validation, the kernel's frames
// (the private `frames` message), and the agreement report's envelope.
// `layout <target> native` dumps the platform views under a node, as
// observation; `layout agree` walks what the session mounted and reports
// only the disagreements the code lets it judge soundly (D2): `stray`,
// `parked-visible`, `leaving-interactive`, `frame`, `hidden`. The walks are
// the platform's (`AgentNativeIOS.swift`, `AgentNativeMac.swift`).
import Foundation
import CoreFoundation
#if os(iOS) || os(tvOS)
import UIKit
#else
import AppKit
#endif

/// One kernel node from `frames`: the parent-relative frame the host is sent.
struct KernelFrame {
    let id: UInt32
    let parent: UInt32?
    let rect: CGRect
    let bits: Int
    var displayNone: Bool { bits & 1 != 0 }
    var transformed: Bool { bits & 2 != 0 }
    var hostOwned: Bool { bits & 4 != 0 }
    var inlineRun: Bool { bits & 8 != 0 }
}

/// The kernel's frames by id and in preorder, with the epoch they were read
/// at and whether `frames` stopped at its cap.
struct KernelFrames {
    var frames: [UInt32: KernelFrame] = [:]
    var order: [UInt32] = []
    var epoch = -1
    var complete = true
    init() {}
    init(_ rows: [KernelFrame]) { for f in rows { frames[f.id] = f; order.append(f.id) } }
}

/// What `layout agree` found, accumulated by a walk and answered bounded.
final class AgreementReport {
    static let kinds = ["stray", "parked-visible", "leaving-interactive", "frame", "hidden"]
    static let walkCap = 20_000
    var incomplete: [String] = []
    var walked: [String] = [], excluded: [String] = []
    var judged = 0, opaque = 0, views = 0
    /// Of the opaque, those inside a view a hatch's region binds, by its sentence (LLP 1075.003.000.001 §3.4).
    var opaqueBy: [String: Int] = [:]
    var parkedRoots = 0, leaving = 0
    var compared = 0, sizeOnly = 0
    var skipped: [String: Int] = [:]
    var hiddenCompared = 0
    var claimed: [String: Int] = [:]
    var counts: [String: Int] = [:]
    var found: [[String: Any]] = []
    let tolerance: CGFloat

    init(tolerance: CGFloat) { self.tolerance = tolerance }

    func skip(_ reason: String) { skipped[reason, default: 0] += 1 }
    func claim(_ hider: String) { claimed[hider, default: 0] += 1 }
    func add(_ kind: String, _ fields: [String: Any]) {
        counts[kind, default: 0] += 1
        var entry = fields
        entry["kind"] = kind
        found.append(entry)
    }
    func incomplete(_ reason: String) { if !incomplete.contains(reason) { incomplete.append(reason) } }

    static func rect(_ r: CGRect) -> [String: Any] { ["x": Agent.r2(r.minX), "y": Agent.r2(r.minY), "w": Agent.r2(r.width), "h": Agent.r2(r.height)] }

    /// A model frame against the kernel's: every edge (or, size only, the
    /// width and height) within one physical pixel.
    func compare(_ id: UInt32, kernel: CGRect, native: CGRect, sizeOnly: Bool) {
        if sizeOnly { self.sizeOnly += 1 } else { compared += 1 }
        let t = tolerance + 0.001
        let off = sizeOnly
            ? abs(native.width - kernel.width) > t || abs(native.height - kernel.height) > t
            : abs(native.minX - kernel.minX) > t || abs(native.minY - kernel.minY) > t
                || abs(native.maxX - kernel.maxX) > t || abs(native.maxY - kernel.maxY) > t
        guard off else { return }
        var fields: [String: Any] = ["id": Int(id), "kernel": Self.rect(kernel), "native": Self.rect(native),
                                     "delta": ["x": Agent.r2(native.minX - kernel.minX), "y": Agent.r2(native.minY - kernel.minY),
                                               "w": Agent.r2(native.width - kernel.width), "h": Agent.r2(native.height - kernel.height)]]
        if sizeOnly { fields["sizeOnly"] = true }
        add("frame", fields)
    }

    func json(limit: Int) -> [String: Any] {
        // The table's order, then id: a reader sees the same list twice.
        let order = Dictionary(uniqueKeysWithValues: Self.kinds.enumerated().map { ($1, $0) })
        let sorted = found.sorted {
            let a = order[$0["kind"] as? String ?? ""] ?? 99, b = order[$1["kind"] as? String ?? ""] ?? 99
            if a != b { return a < b }
            return ($0["id"] as? Int ?? $0["under"] as? Int ?? 0) < ($1["id"] as? Int ?? $1["under"] as? Int ?? 0)
        }
        var out: [String: Any] = [
            "complete": incomplete.isEmpty,
            "incomplete": incomplete,
            "roots": ["walked": walked, "excluded": excluded],
            "coverage": [
                "stray": opaqueBy.isEmpty ? ["judged": judged, "opaque": opaque] : ["judged": judged, "opaque": opaque, "opaqueBy": ["hatch": opaqueBy]],
                "kept": ["parkedRoots": parkedRoots, "leaving": leaving],
                "frame": ["compared": compared, "sizeOnly": sizeOnly, "skipped": skipped],
                "hidden": ["compared": hiddenCompared, "claimed": claimed],
            ] as [String: Any],
            "counts": counts,
            "disagreements": Array(sorted.prefix(limit)),
            "tolerance": ["px": Agent.r2(tolerance)],
        ]
        if sorted.count > limit { out["truncated"] = ["disagreements"] }
        return out
    }
}

extension Agent {
    /// Most targets one `layout` `targets` snapshot request accepts.
    static let maxLayoutTargets = 64

    /// A JSON integer: a number with no fraction, never a Boolean.
    static func integer(_ value: Any?) -> Int? {
        guard let n = value as? NSNumber, CFGetTypeID(n) != CFBooleanGetTypeID() else { return nil }
        let d = n.doubleValue
        guard d.isFinite, d.rounded() == d, abs(d) < 1e9 else { return nil }
        return Int(d)
    }

    private static func layoutNodeId(_ value: Any) -> Int? {
        guard let n = value as? NSNumber, CFGetTypeID(n) != CFBooleanGetTypeID() else { return nil }
        let d = n.doubleValue
        guard d.isFinite, d.rounded() == d, d >= 0, d <= Double(UInt32.max) else { return nil }
        return Int(d)
    }

    /// Apply host-level visibility and cover rules (`inactive` under a macOS cover,
    /// `unshown` for an iOS/tvOS header node left out by its bar) synchronously in place.
    func applyTreeVisibility(_ nodes: [[String: Any]]) -> [[String: Any]] {
        #if os(macOS)
        // Under a full-screen route's cover nothing else is a target (LLP 1115.002 D7.6).
        guard presenter.navigation.stackSplit.blockingCoverPane != nil else { return nodes }
        return nodes.map { row in
            guard let id = Self.layoutNodeId(row["id"] as Any),
                  let node = presenter.textHost(UInt32(id)),
                  presenter.coverBlocks(node) else { return row }
            var row = row
            row["inactive"] = true
            return row
        }
        #elseif os(iOS) || os(tvOS)
        // A header node the navigation bar leaves out (LLP 1116 D2).
        let unshown = presenter.navigation.unshownByBar()
        guard !unshown.isEmpty else { return nodes }
        return nodes.map { row in
            guard let id = Self.layoutNodeId(row["id"] as Any),
                  let node = presenter.views[UInt32(id)],
                  let why = unshown[node.id] else { return row }
            var row = row
            row["unshown"] = why
            return row
        }
        #else
        return nodes
        #endif
    }

    /// Resolve unique active (or covered) shown node IDs by exact UTF-8 bytes so
    /// canonically equivalent strings (`"\u{00e9}"` vs `"e\u{0301}"`) stay distinct,
    /// matching the runner, web, and painted hosts.
    static func resolveLayoutTargetIds(nodes: [[String: Any]], targets: [String]) -> [Int] {
        var ids: [Int] = []
        var seenTargets = Set<[UInt8]>()
        var seenIds = Set<Int>()
        for target in targets {
            let targetBytes = Array(target.utf8)
            guard seenTargets.insert(targetBytes).inserted else { continue }
            let matches = nodes.filter {
                guard let testId = ($0["props"] as? [String: Any])?["testId"] as? String else { return false }
                return testId.utf8.elementsEqual(targetBytes)
            }
            let active = matches.filter { ($0["inactive"] as? Bool) != true }
            let candidates = active.isEmpty ? matches : active
            guard candidates.count == 1, let node = candidates.first,
                  node["unshown"] == nil,
                  let id = Self.layoutNodeId(node["id"] as Any),
                  seenIds.insert(id).inserted else { continue }
            ids.append(id)
        }
        return ids
    }

    /// Runner commit identity (`generation`, `incarnation`, `epoch`) pinned across a multi-read snapshot.
    struct SnapshotTags: Equatable {
        let generation: Int
        let incarnation: Int
        let epoch: Int

        init(generation: Int, incarnation: Int, epoch: Int) {
            self.generation = generation
            self.incarnation = incarnation
            self.epoch = epoch
        }

        init?(_ object: [String: Any]) {
            guard let generation = Agent.snapshotTag(object["generation"]),
                  let incarnation = Agent.snapshotTag(object["incarnation"]),
                  let epoch = Agent.snapshotTag(object["epoch"]) else { return nil }
            self.generation = generation
            self.incarnation = incarnation
            self.epoch = epoch
        }

        func apply(to reply: inout [String: Any]) {
            reply["generation"] = generation
            reply["incarnation"] = incarnation
            reply["epoch"] = epoch
        }
    }

    private static func snapshotTag(_ value: Any?) -> Int? {
        guard let n = value as? NSNumber, CFGetTypeID(n) != CFBooleanGetTypeID() else { return nil }
        let d = n.doubleValue
        guard d.isFinite, d.rounded() == d, d >= 0, d <= 9_007_199_254_740_991 else { return nil }
        return Int(d)
    }

    /// The runner's current `(generation, incarnation, epoch)`, or nil if unreadable.
    func currentSnapshotTags() -> SnapshotTags? {
        guard let d = session.agent("{\"op\":\"tags\"}").data(using: .utf8),
              let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any] else { return nil }
        return SnapshotTags(o)
    }

    /// Assemble a `layout` snapshot pinned to one runner commit `(generation, incarnation, epoch)`.
    /// Missing or invalid commit identity is returned as `malformed: true`; a change between two
    /// valid commit identities is returned as a host refusal.
    static func assembleLayoutDetails(
        ids: [Int],
        expected: SnapshotTags,
        readTags: () -> SnapshotTags?,
        readDetail: (Int) -> [String: Any],
        clock: Double,
        viewport: CGSize
    ) -> [String: Any] {
        var details: [[String: Any]] = []
        details.reserveCapacity(ids.count)
        for id in ids {
            let detail = readDetail(id)
            guard let detailTags = SnapshotTags(detail) else {
                return ["malformed": true, "error": "layout snapshot: node #\(id) detail omitted valid commit tags"]
            }
            guard detailTags == expected else {
                return ["error": "layout snapshot spanned a commit during inspection"]
            }
            details.append(detail)
        }
        guard let final = readTags() else {
            return ["malformed": true, "error": "layout snapshot: unreadable runner tags"]
        }
        guard final == expected else {
            return ["error": "layout snapshot spanned a commit during inspection"]
        }
        var reply: [String: Any] = [
            "clock": clock,
            "viewport": ["w": Agent.r2(viewport.width), "h": Agent.r2(viewport.height)],
            "details": details,
        ]
        expected.apply(to: &reply)
        return reply
    }

    /// Resolve `targets` against one runner tree and read their details pinned to that tree's commit.
    static func assembleLayoutTargets(
        targets: [String],
        readTree: () -> [String: Any]?,
        applyVisibility: ([[String: Any]]) -> [[String: Any]],
        readDetails: ([Int], SnapshotTags) -> [String: Any]
    ) -> [String: Any] {
        guard let snapshot = readTree() else {
            return ["malformed": true, "error": "unreadable tree"]
        }
        if snapshot["error"] != nil || snapshot["malformed"] != nil { return snapshot }
        guard let rawNodes = snapshot["nodes"] as? [[String: Any]],
              let treeTags = SnapshotTags(snapshot) else {
            return ["malformed": true, "error": "unreadable tree"]
        }
        let nodes = applyVisibility(rawNodes)
        let ids = resolveLayoutTargetIds(nodes: nodes, targets: targets)
        var reply = readDetails(ids, treeTags)
        if reply["error"] != nil || reply["malformed"] != nil { return reply }
        precondition(SnapshotTags(reply) == treeTags, "layout targets snapshot must keep its tree commit")
        reply["tree"] = nodes
        reply["ids"] = ids
        return reply
    }

    /// A snapshot joins the runner's tree and tags to the presenter's views, so the presenter must have applied every
    /// batch the runner made before the read. `drainAll` ran before this request, but `drainLaunch` and
    /// `waitUntilReady` can turn the run loop after it, and a batch can wait or be published meanwhile: the read
    /// drains again first. A read served during an active landing or apply cannot finish that batch first, and owner
    /// work finishing during the read can publish a newer batch; in either case the presenter shows an older commit
    /// than the reply's tags, so the reply is refused.
    private var presenterBehindRunner: Bool {
        session.landing || session.insideApply || session.isApplyingPresentation
            || !session.pending.isEmpty || session.hasPublished()
    }

    private func presented(_ read: () -> [String: Any]) -> [String: Any] {
        let behind = "layout snapshot: the presenter has not applied the runner's newest commit. Run clock settle first."
        guard !session.landing, !session.insideApply, !session.isApplyingPresentation else {
            return ["error": behind]
        }
        session.drainForRead()
        guard !presenterBehindRunner else { return ["error": behind] }
        let reply = showingHeldMotion(read)
        guard reply["error"] == nil, reply["malformed"] == nil, presenterBehindRunner else { return reply }
        return ["error": behind]
    }

    private func layoutTargets(_ targets: [String], plan: Bool) -> [String: Any] {
        #if os(iOS)
        if presenter.navigation.holdsAgentTargets {
            return ["error": "The UIKit targets are moving. Run clock settle first."]
        }
        #endif
        // Read the runner tree directly and apply host visibility/cover rules in this
        // main-thread turn without requesting iframe guest outlines, which pump RunLoop.main.
        return Self.assembleLayoutTargets(
            targets: targets,
            readTree: {
                guard let data = session.agent("{\"op\":\"tree\"}").data(using: .utf8) else { return nil }
                return try? JSONSerialization.jsonObject(with: data) as? [String: Any]
            },
            applyVisibility: applyTreeVisibility,
            readDetails: { ids, treeTags in layoutDetails(ids, plan: plan, expected: treeTags) }
        )
    }

    /// The inspection forms of `layout` (LLP 1080.001 D1, D2) and multi-target
    /// snapshots (`targets`), validated strictly; nil for an ordinary `layout` request.
    func inspectLayout(_ req: [String: Any]) -> [String: Any]? {
        let pick = req["world"] != nil || req["entity"] != nil || req["contact"] != nil || req["x"] != nil || req["y"] != nil
        if let rawTargets = req["targets"] {
            if req["id"] != nil || req["native"] != nil || req["agree"] != nil || pick {
                return ["malformed": true, "error": "layout: targets cannot be combined with id, native, agree, at or world"]
            }
            guard let list = rawTargets as? [Any], !list.isEmpty, list.count <= Self.maxLayoutTargets else {
                return ["malformed": true, "error": "layout: targets must be a non-empty array of at most \(Self.maxLayoutTargets) string testIds"]
            }
            var targets: [String] = []
            targets.reserveCapacity(list.count)
            for item in list {
                guard let target = item as? String else {
                    return ["malformed": true, "error": "layout: targets must be a non-empty array of at most \(Self.maxLayoutTargets) string testIds"]
                }
                targets.append(target)
            }
            return presented { layoutTargets(targets, plan: req["plan"] as? Bool == true) }
        }
        if let native = req["native"] {
            guard let spec = native as? [String: Any] else { return ["malformed": true, "error": "layout native: `native` must be an object"] }
            if let extra = spec.keys.first(where: { $0 != "depth" && $0 != "limit" }) { return ["malformed": true, "error": "layout native: unknown field \(extra)"] }
            guard let id = Agent.integer(req["id"]), id >= 0 else { return ["malformed": true, "error": "layout native needs a target"] }
            if req["agree"] != nil || pick { return ["malformed": true, "error": "layout native: refused with agree, at or world"] }
            let depth = spec["depth"] == nil ? 3 : Agent.integer(spec["depth"]), limit = spec["limit"] == nil ? 200 : Agent.integer(spec["limit"])
            guard let depth, (1...12).contains(depth) else { return ["malformed": true, "error": "layout native: depth must be an integer in 1...12"] }
            guard let limit, (1...2000).contains(limit) else { return ["malformed": true, "error": "layout native: limit must be an integer in 1...2000"] }
            return nativeSubviews(UInt32(id), depth: depth, limit: limit, plan: req["plan"] as? Bool == true)
        }
        if let agree = req["agree"] {
            guard let flag = agree as? NSNumber, CFGetTypeID(flag) == CFBooleanGetTypeID(), flag.boolValue else { return ["malformed": true, "error": "layout agree: `agree` must be true"] }
            if req["id"] != nil || pick { return ["malformed": true, "error": "layout agree: refused with a target, at or world (no scoped form)"] }
            let limit = req["limit"] == nil ? 32 : Agent.integer(req["limit"])
            guard let limit, (1...500).contains(limit) else { return ["malformed": true, "error": "layout agree: limit must be an integer in 1...500"] }
            return agreement(limit: limit)
        }
        return nil
    }

    /// The kernel's frames (the private `frames` message), with the tags
    /// they were read at.
    func kernelFrames() -> KernelFrames? {
        guard let d = session.agent("{\"op\":\"frames\"}").data(using: .utf8),
              let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any],
              let rows = o["nodes"] as? [[Any]] else { return nil }
        var out = KernelFrames(rows.compactMap { row -> KernelFrame? in
            guard row.count == 7, let id = Agent.integer(row[0]) else { return nil }
            let n = row.dropFirst(2).map { ($0 as? NSNumber)?.doubleValue ?? 0 }
            return KernelFrame(id: UInt32(id), parent: Agent.integer(row[1]).map(UInt32.init), rect: CGRect(x: n[0], y: n[1], width: n[2], height: n[3]), bits: Int(n[4]))
        })
        out.epoch = Agent.integer(o["epoch"]) ?? -1
        out.complete = o["complete"] as? Bool ?? false
        return out
    }

    /// The runner's epoch now: a walk that spans a commit says so (`spanned`).
    func currentEpoch() -> Int {
        guard let d = session.agent("{\"op\":\"tags\"}").data(using: .utf8),
              let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any] else { return -2 }
        return Agent.integer(o["epoch"]) ?? -2
    }

    /// The runner's half of `layout <id>`, or its refusal: liveness first,
    /// so only a retired id is ever called stale (D1).
    func runnerNode(_ id: UInt32, plan: Bool = false) -> [String: Any] {
        guard let d = session.agent("{\"op\":\"node\",\"id\":\(id),\"plan\":\(plan)}").data(using: .utf8),
              let node = (try? JSONSerialization.jsonObject(with: d)) as? [String: Any] else { return ["error": "node #\(id): unreadable"] }
        return node
    }
}

// The target is the mounted model geometry; the presentation tree is read
// independently. A missing presentation never borrows the target's value.
extension Agent {
    func geometry(_ view: NodeView, region: CGRect? = nil) -> [String: Any] {
        let local = region ?? view.bounds
        var result: [String: Any] = ["target": AgreementReport.rect(box(view, region: local)), "space": "viewport", "source": "model-view"]
        #if os(macOS)
        let layer = view.layer
        let destination = presenter.viewport.contentView.layer
        #else
        let layer: CALayer? = view.layer
        let destination: CALayer? = presenter.viewport.layer
        #endif
        guard view.window === presenter.viewport.window, view.placedAncestor?.placement == nil,
              let shown = layer?.presentation(), let port = destination?.presentation() else {
            result["presented"] = ["unavailable": "no comparable presentation layer"]
            return result
        }
        guard local == view.bounds || shown.bounds == view.bounds else {
            result["presented"] = ["unavailable": "fragment geometry during an animated bounds change"]
            return result
        }
        let rect = shown.convert(local == view.bounds ? shown.bounds : local, to: port)
        #if os(macOS)
        let origin = port.bounds.origin
        #else
        let margins = presenter.pageMargins
        let origin = CGPoint(x: port.bounds.minX + margins.left, y: port.bounds.minY + margins.top)
        #endif
        result["presented"] = AgreementReport.rect(rect.offsetBy(dx: -origin.x, dy: -origin.y))
        return result
    }
    #if os(macOS)
    static func scrollGeometry(_ scroll: NSScrollView) -> [String: Any] {
        let model = scroll.contentView.bounds.origin
        let shown = scroll.contentView.layer?.presentation()?.bounds.origin
        return ["target": ["sx": r2(model.x), "sy": r2(model.y)],
                "presented": shown.map { ["sx": r2($0.x), "sy": r2($0.y)] as [String: Any] } ?? ["unavailable": "no presentation layer"],
                "source": "NSClipView.bounds"]
    }
    #else
    static func scrollGeometry(_ scroll: UIScrollView) -> [String: Any] {
        let model = scroll.bounds.origin
        let shown = scroll.layer.presentation()?.bounds.origin
        return ["target": ["sx": r2(model.x), "sy": r2(model.y)],
                "presented": shown.map { ["sx": r2($0.x), "sy": r2($0.y)] as [String: Any] } ?? ["unavailable": "no presentation layer"],
                "source": "UIScrollView.bounds"]
    }
    #endif

    /// Reads one top-level object field from a JSON object without asking `JSONSerialization`
    /// to parse sibling fields (such as runner `slots` carrying 309-digit float literals like `1e308`).
    static func topLevelJSONObjectField(_ key: String, in json: String) -> [String: Any]? {
        let bytes = Array(json.utf8)
        let target = Array(key.utf8)
        let count = bytes.count
        var i = 0
        func skipWS() {
            while i < count {
                let b = bytes[i]
                if b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0D { i += 1 } else { break }
            }
        }
        func skipString() -> Range<Int>? {
            guard i < count, bytes[i] == 0x22 else { return nil }
            let start = i
            i += 1
            while i < count {
                let b = bytes[i]
                if b == 0x5C {
                    i += 2
                    if i > count { return nil }
                } else if b == 0x22 {
                    i += 1
                    return start..<i
                } else {
                    i += 1
                }
            }
            return nil
        }
        func skipValue() -> Range<Int>? {
            skipWS()
            guard i < count else { return nil }
            let start = i
            let b = bytes[i]
            if b == 0x22 { return skipString() }
            if b == 0x7B || b == 0x5B {
                var depth = 0
                while i < count {
                    let c = bytes[i]
                    if c == 0x22 {
                        guard skipString() != nil else { return nil }
                        continue
                    }
                    if c == 0x7B || c == 0x5B { depth += 1 }
                    else if c == 0x7D || c == 0x5D {
                        depth -= 1
                        if depth == 0 { i += 1; return start..<i }
                    }
                    i += 1
                }
                return nil
            }
            while i < count {
                let c = bytes[i]
                if c == 0x2C || c == 0x7D || c == 0x5D || c == 0x20 || c == 0x09 || c == 0x0A || c == 0x0D { break }
                i += 1
            }
            return i > start ? start..<i : nil
        }
        skipWS()
        guard i < count, bytes[i] == 0x7B else { return nil }
        i += 1
        var matched: Range<Int>?
        while true {
            skipWS()
            if i < count, bytes[i] == 0x7D { break }
            guard let keyRange = skipString() else { return nil }
            skipWS()
            guard i < count, bytes[i] == 0x3A else { return nil }
            i += 1
            guard let valueRange = skipValue() else { return nil }
            let inner = bytes[(keyRange.lowerBound + 1)..<(keyRange.upperBound - 1)]
            let isMatch: Bool
            if inner.contains(0x5C) {
                let decoded = (try? JSONSerialization.jsonObject(with: Data(bytes[keyRange]), options: .fragmentsAllowed)) as? String
                isMatch = decoded == key
            } else {
                isMatch = inner.elementsEqual(target)
            }
            if isMatch { matched = valueRange }
            skipWS()
            guard i < count else { return nil }
            if bytes[i] == 0x2C { i += 1 }
            else if bytes[i] == 0x7D { break }
            else { return nil }
        }
        guard let matched else { return nil }
        return (try? JSONSerialization.jsonObject(with: Data(bytes[matched]))) as? [String: Any]
    }
}
