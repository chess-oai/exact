// @ref LLP 1115.002 D8.2 — the containing block a host gives a subtree it
// shows in a view of its own: a pane or a sheet (BlockHostMac.swift).
import CoreGraphics
import Foundation
import CExact

/// The containing block a native container gives one subtree, in points.
package struct HostBlock: Equatable {
    /// One axis: a size, a maximum, a limit for automatic content fitting,
    /// the region a `position-area` option places the box in (fit-content
    /// across, min-content winning; its content's height down), or the axis
    /// a container sizes to the content, measured as a region with the box's
    /// own percentages there cyclic (`BlockAxis::Content`, LLP 1123 D7).
    package enum Axis: Equatable {
        case size(CGFloat), fill(CGFloat), atMost(CGFloat), fit(CGFloat), region(CGFloat), content(CGFloat), stretch(CGFloat), inset(CGFloat, CGFloat)
        fileprivate var wire: (length: CGFloat, policy: CGFloat) {
            switch self {
            case .size(let length): (length, 0)
            case .fill(let length): (length, 4)
            case .atMost(let length): (length, 1)
            case .fit(let length): (length, 2)
            case .region(let length): (length, 3)
            case .content(let length): (length, 5)
            case .stretch(let length): (length, 6)
            case .inset(let basis, _): (basis, 7)
            }
        }
        fileprivate static func fromWire(length: CGFloat, room: CGFloat, policy: UInt32) -> Axis {
            switch policy {
            case 0: .size(length)
            case 2: .fit(length)
            case 3: .region(length)
            case 4: .fill(length)
            case 5: .content(length)
            case 6: .stretch(length)
            case 7: .inset(length, room)
            default: .atMost(length)
            }
        }
    }
    /// The ordered flips composed into physical side indices, low two bits first.
    package struct Tactic: Hashable {
        var sides: UInt32 = 228 // top, right, bottom, left
        package static let none = Tactic()
    }
    var width: Axis, height: Axis
    var tactic: Tactic = .none
    package init(width: Axis, height: Axis, tactic: Tactic = .none) { (self.width, self.height, self.tactic) = (width, height, tactic) }
    /// A pane's: the block is its size.
    package static func size(_ size: CGSize) -> HostBlock { HostBlock(width: .size(size.width), height: .size(size.height)) }
    /// A native results viewport stretches its root on auto-sized axes.
    static func stretch(_ size: CGSize) -> HostBlock { HostBlock(width: .stretch(size.width), height: .stretch(size.height)) }
    /// A sheet's: as large as its content, at most this.
    static func atMost(_ size: CGSize) -> HostBlock { HostBlock(width: .atMost(size.width), height: .atMost(size.height)) }
    /// A modal route fits an automatic size; its authored size and minimum win.
    static func fit(_ size: CGSize) -> HostBlock { HostBlock(width: .fit(size.width), height: .fit(size.height)) }
    /// A popover's position-area option (`PositionArea.place`).
    static func region(_ size: CGSize, tactic: Tactic = .none) -> HostBlock { HostBlock(width: .region(size.width), height: .region(size.height), tactic: tactic) }

    struct Measurement {
        var used: CGSize
        var box: PositionArea.Measured
    }
}

/// Where a host shows a block in place (LLP 1123 D2): its rectangle in the
/// local coordinates of `within`, a node that holds it in the host's
/// hierarchy as in the document.
package struct BlockPlacement: Equatable {
    package var rect: CGRect
    package var within: UInt32
    /// A scrollport's offset in block points, including zero; nil for a fixed allocation.
    package var contentOffset: CGPoint?
    package init(rect: CGRect, within: UInt32, contentOffset: CGPoint? = nil) { (self.rect, self.within, self.contentOffset) = (rect, within, contentOffset) }
}

/// How a host shows a route's block against its stack's top (LLP 1127 D5),
/// as claim kind 23 says it: in its stack, beside the top and live (a
/// split's list beside its detail), under a pane over it and not live (a
/// split's detail under the list over it, its columns under a sheet), or
/// hidden though its stack selects it (a split's detail the router keeps
/// behind the folded list, D12), which holds no lock.
package enum BlockShown: Float {
    case inStack = 0, beside = 1, under = 2, hidden = 3
}

extension Runtime {
    /// Subtrees' containing blocks (nil takes one back) under one layout,
    /// through the door the covers use (`exact_host_covers`, kinds 4 and 5),
    /// and where the blocks are shown when the host shows them in place
    /// (kinds 6 and 13; kind 7 forgets one), which only the runner's geometry
    /// reads (LLP 1123 D2). `shows` shows a split's own placeholder, or hides
    /// it again (kinds 14 and 15, LLP 1116.006 D2), in the same layout.
    func blocks(_ blocks: [(UInt32, HostBlock?)], placements: [(UInt32, BlockPlacement?)] = [], shows: [(UInt32, Bool)] = []) -> Batch {
        let bytes = Self.blockRecords(blocks, placements: placements, shows: shows)
        return self.blocks(bytes)
    }

    func blocks(_ records: Data) -> Batch { on(layout: true) { read(exact_host_covers(rt, write(records))) } }

    /// `shown` says how blocks show against their stacks' tops (kind 23,
    /// LLP 1127 D5), applied once the blocks stand. `inPlace` says, by a
    /// stack's root route, whether the stack shows the route above it in
    /// place (kind 32, LLP 1123, "A route in place of another").
    static func blockRecords(_ blocks: [(UInt32, HostBlock?)], placements: [(UInt32, BlockPlacement?)] = [], shows: [(UInt32, Bool)] = [],
                             shown: [(UInt32, BlockShown)] = [], inPlace: [(UInt32, Bool)] = [], barItems: [(UInt32, Bool)] = [],
                             sideBars: [(UInt32, (CGFloat, CGFloat))] = [],
                             fitUnsettled: [(UInt32, Bool)] = [], fitAdopts: [(UInt32, Bool)] = []) -> Data {
        var bytes = Data(capacity: (blocks.count + placements.count + shows.count + shown.count + inPlace.count + barItems.count + sideBars.count + fitUnsettled.count + fitAdopts.count) * 36)
        let append = { (words: [UInt32]) in
            for word in words { withUnsafeBytes(of: word.littleEndian) { bytes.append(contentsOf: $0) } }
        }
        for (view, shown) in shows { append([view, shown ? 14 : 15, 0, 0, 0, 0]) }
        for (view, block) in blocks {
            if let block, case .inset(let basis, let room) = block.height {
                let width = block.width.wire
                append([view, 35, Float(width.length).bitPattern, Float(basis).bitPattern, Float(room).bitPattern,
                        Float(width.policy).bitPattern, Float(7.0).bitPattern, block.tactic.sides, 0])
            } else {
                let width = block?.width.wire, height = block?.height.wire
                let lengths = [width?.length ?? 0, height?.length ?? 0, width?.policy ?? 0, height?.policy ?? 0].map { Float($0).bitPattern }
                append([view, block == nil ? 5 : 4] + lengths + (block.map { [$0.tactic.sides] } ?? []))
            }
        }
        for (view, placement) in placements {
            guard let placement else {
                append([view, 7, 0, 0, 0, 0])
                continue
            }
            let r = placement.rect
            let offset = placement.contentOffset ?? .zero
            append([view, placement.contentOffset == nil ? 6 : 13] + [r.minX, r.minY, r.width, r.height].map { Float($0).bitPattern } + [placement.within] + [offset.x, offset.y].map { Float($0).bitPattern })
        }
        for (view, sides) in sideBars { append([view, 28, Float(sides.0).bitPattern, Float(sides.1).bitPattern, 0, 0]) }
        for (view, how) in shown { append([view, 23, how.rawValue.bitPattern, 0, 0, 0]) }
        for (root, on) in inPlace { append([root, 32, Float(on ? 1 : 0).bitPattern, 0, 0, 0]) }
        // Whether a given block is a navigation bar's item (LLP 1141.004 D3), after the blocks
        for (view, item) in barItems { append([view, 27, Float(item ? 1 : 0).bitPattern, 0, 0, 0]) }
        // Fitted owner unsettled flag and trial carry adoption (LLP 1123 D7), applied after owner updates
        for (view, unsettled) in fitUnsettled { append([view, 33, Float(unsettled ? 1 : 0).bitPattern, 0, 0, 0]) }
        for (view, adopt) in fitAdopts { append([view, 34, Float(adopt ? 1 : 0).bitPattern, 0, 0, 0]) }
        return bytes
    }
}

extension Runtime {
    /// What `view`'s subtree would measure in `block`, its used size, border
    /// box and margins as that trial layout resolves them (`exact_measure_block`):
    /// nothing is laid out or sent, so a host can weigh several
    /// blocks for one box; nil when refused (a view that holds no block).
    func measureBlock(_ view: UInt32, in block: HostBlock) -> HostBlock.Measurement? {
        return on(busy: nil) {
            let width = block.width.wire, height = block.height.wire
            let len = exact_measure_block(rt, view, Float(width.length), Float(height.length), UInt32(width.policy), UInt32(height.policy), block.tactic.sides)
            guard len == 32 else { return nil }
            guard let out = UnsafeRawPointer(exact_out(rt)) else { return nil }
            let f = { (i: Int) in CGFloat(Float(bitPattern: UInt32(littleEndian: out.loadUnaligned(fromByteOffset: 4 * i, as: UInt32.self)))) }
            return HostBlock.Measurement(used: CGSize(width: f(0), height: f(1)),
                                         box: PositionArea.Measured(size: CGSize(width: f(2), height: f(3)),
                                              margins: PositionArea.Margins(top: f(4), right: f(5), bottom: f(6), left: f(7))))
        }
    }

    /// Border-box placement, block and flip state for a block-`anchor()` popover
    /// (`exact_measure_block` with policy 8, LLP 1021 D2).
    package struct AnchorPlacement: Equatable {
        package var origin: CGPoint
        package var size: CGSize
        package var block: HostBlock
        package var flipped: Bool
    }

    /// Evaluates `exact_kernel::position_try::anchor::place` and the card's
    /// viewport inline origin for `view` against `source` in `viewport`.
    func placeAnchorPopover(_ view: UInt32, source: CGRect?, viewport: CGSize, flipped: Bool) -> AnchorPlacement? {
        on(busy: nil) {
            var payload = Data(capacity: 32)
            let putU32 = { (w: UInt32) in withUnsafeBytes(of: w.littleEndian) { payload.append(contentsOf: $0) } }
            let putF32 = { (v: CGFloat) in putU32(Float(v).bitPattern) }
            if let source {
                putU32(1)
                putF32(source.origin.x); putF32(source.origin.y)
                putF32(source.size.width); putF32(source.size.height)
            } else {
                putU32(0); putF32(0); putF32(0); putF32(0); putF32(0)
            }
            putF32(viewport.width); putF32(viewport.height)
            putU32(flipped ? 1 : 0)
            let written = write(payload)
            let len = exact_measure_block(rt, view, 0, 0, 8, UInt32(written), 0)
            guard len == 44, let out = UnsafeRawPointer(exact_out(rt)) else { return nil }
            let u = { (i: Int) in UInt32(littleEndian: out.loadUnaligned(fromByteOffset: 4 * i, as: UInt32.self)) }
            let f = { (i: Int) in CGFloat(Float(bitPattern: u(i))) }
            let block = HostBlock(
                width: HostBlock.Axis.fromWire(length: f(4), room: 0, policy: u(5)),
                height: HostBlock.Axis.fromWire(length: f(6), room: f(7), policy: u(8)),
                tactic: HostBlock.Tactic(sides: u(9))
            )
            return AnchorPlacement(
                origin: CGPoint(x: f(0), y: f(1)),
                size: CGSize(width: f(2), height: f(3)),
                block: block,
                flipped: u(10) != 0
            )
        }
    }

    /// Result of one fitted-sheet candidate step (`exact_measure_block` with policy 7, LLP 1123 D7).
    package struct FitStepResult: Equatable {
        package var value: CGFloat
        package var natural: CGFloat
        package var done: Bool
        package var settled: Bool
        package var fastHit: Bool
        package var rounds: UInt32
    }

    /// Outcome of a synchronous fitted-sheet candidate step (`stepOwnerFit`).
    package enum FitStepCall: Equatable {
        /// The runtime is currently serving a worker slice; retry via `session.whenIdle`.
        case busy
        /// The kernel refused the step (e.g. view destroyed or malformed input).
        case refused
        case ok(FitStepResult)
    }

    /// Evaluates one fitted candidate in D9's private copy (`Kernel::step_owner_fit`, LLP 1123 D7)
    /// without mutating the live kernel.
    package func stepOwnerFit(
        _ view: UInt32,
        candidate: CGFloat,
        maximum: CGFloat,
        below: CGFloat,
        block: HostBlock,
        covers: [(UInt32, UInt32)],
        update: Data,
        shownFitted: Bool,
        reset: Bool
    ) -> FitStepCall {
        return on(busy: .busy) {
            var payload = Data(capacity: 32 + covers.count * 8 + update.count)
            let putU32 = { (w: UInt32) in withUnsafeBytes(of: w.littleEndian) { payload.append(contentsOf: $0) } }
            let putF32 = { (v: CGFloat) in putU32(Float(v).bitPattern) }
            let bw = block.width.wire, bh = block.height.wire
            putF32(below)
            putF32(bw.length)
            putF32(bh.length)
            putU32(UInt32(bw.policy))
            putU32(UInt32(bh.policy))
            putU32(block.tactic.sides)
            putU32(UInt32(covers.count))
            for (cid, ckind) in covers { putU32(cid); putU32(ckind) }
            putU32(UInt32(update.count))
            payload.append(update)
            let written = write(payload)
            let flags: UInt32 = (shownFitted ? 1 : 0) | (reset ? 2 : 0)
            let len = exact_measure_block(rt, view, Float(candidate), Float(maximum), 7, UInt32(written), flags)
            guard len == 20, let out = UnsafeRawPointer(exact_out(rt)) else { return .refused }
            let u = { (i: Int) in UInt32(littleEndian: out.loadUnaligned(fromByteOffset: 4 * i, as: UInt32.self)) }
            let f = { (i: Int) in CGFloat(Float(bitPattern: u(i))) }
            let outFlags = u(2)
            return .ok(FitStepResult(
                value: f(0),
                natural: f(1),
                done: (outFlags & 1) != 0,
                settled: (outFlags & 2) != 0,
                fastHit: (outFlags & 4) != 0,
                rounds: u(3)
            ))
        }
    }

    /// What moves whenever `measureBlock` could answer otherwise (`exact_layout_stamp`).
    func layoutStamp() -> UInt64 {
        on(busy: 0) { exact_layout_stamp(rt) }
    }
}
