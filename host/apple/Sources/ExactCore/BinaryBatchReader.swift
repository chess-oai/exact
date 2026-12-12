// Zero-copy little-endian binary wire decoder (`0xEB 0x01`) paired with `host/apple/src/batch_bin.rs`.
// Auto-dispatched from `Batch.decodeWire` when the first two bytes are `[0xEB, 0x01]`.
import CExact
import Foundation

package struct BinaryBatchReader {
    private let bytes: UnsafeBufferPointer<UInt8>
    private let base: UnsafePointer<UInt8>?
    private let count: Int
    private var offset = 0
    private let colorChannels: ((BatchValue, Bool) -> [Double]?)?
    private let profileResolver: AssetResolver?

    private static let presentProperties: [String] = [
        "translate", "scale", "rotate", "layout", "height",
        "opacity", "flight", "clip", "filter", "backdrop",
    ]
    private static let viewKinds: [String] = [
        "view", "text", "image", "scroll", "input", "button",
        "canvas", "canvas2d", "video", "svg", "list", "symbol",
    ]
    private static let maxFloatMagnitude = Double(Float.greatestFiniteMagnitude)

    package init(
        bytes: UnsafeBufferPointer<UInt8>,
        colorChannels: ((BatchValue, Bool) -> [Double]?)? = nil,
        profileResolver: AssetResolver? = nil
    ) {
        self.bytes = bytes
        self.base = bytes.baseAddress
        self.count = bytes.count
        self.colorChannels = colorChannels
        self.profileResolver = profileResolver
    }

    @inline(__always)
    var currentOffset: Int { offset }

    @inline(__always)
    private var remaining: Int { count &- offset }

    @inline(__always)
    mutating func u8() throws -> UInt8 {
        guard remaining >= 1, let base else { throw BatchReader.Invalid.wire }
        let v = base[offset]
        offset &+= 1
        return v
    }

    @inline(__always)
    mutating func u32() throws -> UInt32 {
        guard remaining >= 4, let base else { throw BatchReader.Invalid.wire }
        let v = UInt32(littleEndian: UnsafeRawPointer(base.advanced(by: offset)).loadUnaligned(as: UInt32.self))
        offset &+= 4
        return v
    }

    @inline(__always)
    mutating func u64() throws -> UInt64 {
        guard remaining >= 8, let base else { throw BatchReader.Invalid.wire }
        let v = UInt64(littleEndian: UnsafeRawPointer(base.advanced(by: offset)).loadUnaligned(as: UInt64.self))
        offset &+= 8
        return v
    }

    @inline(__always)
    private mutating func i64() throws -> Int64 {
        Int64(bitPattern: try u64())
    }

    @inline(__always)
    mutating func f32() throws -> Double {
        let bits = try u32()
        let v = Double(Float(bitPattern: bits))
        guard v.isFinite else { throw BatchReader.Invalid.wire }
        return v
    }

    @inline(__always)
    private mutating func f64() throws -> Double {
        let bits = try u64()
        let v = Double(bitPattern: bits)
        guard v.isFinite else { throw BatchReader.Invalid.wire }
        return v
    }

    @inline(__always)
    private mutating func varU32() throws -> UInt32 {
        guard remaining >= 1, let base else { throw BatchReader.Invalid.wire }
        let b0 = base[offset]
        offset &+= 1
        if b0 < 0x80 { return UInt32(b0) }
        return try varU32Slow(UInt32(b0 & 0x7F))
    }

    private mutating func varU32Slow(_ initial: UInt32) throws -> UInt32 {
        var result = initial
        var shift: UInt32 = 7
        guard let base else { throw BatchReader.Invalid.wire }
        while true {
            guard remaining >= 1, shift < 35 else { throw BatchReader.Invalid.wire }
            let b = base[offset]
            offset &+= 1
            // Reject non-canonical trailing-zero continuation bytes and >32-bit overflow.
            if b == 0 { throw BatchReader.Invalid.wire }
            if shift == 28 && (b & 0xF0) != 0 { throw BatchReader.Invalid.wire }
            result |= UInt32(b & 0x7F) << shift
            if b < 0x80 { return result }
            shift &+= 7
        }
    }

    @inline(__always)
    mutating func varU64() throws -> UInt64 {
        guard remaining >= 1, let base else { throw BatchReader.Invalid.wire }
        let b0 = base[offset]
        offset &+= 1
        if b0 < 0x80 { return UInt64(b0) }
        return try varU64Slow(UInt64(b0 & 0x7F))
    }

    private mutating func varU64Slow(_ initial: UInt64) throws -> UInt64 {
        var result = initial
        var shift: UInt64 = 7
        guard let base else { throw BatchReader.Invalid.wire }
        while true {
            guard remaining >= 1, shift < 70 else { throw BatchReader.Invalid.wire }
            let b = base[offset]
            offset &+= 1
            if b == 0 { throw BatchReader.Invalid.wire }
            if shift == 63 && b > 1 { throw BatchReader.Invalid.wire }
            result |= UInt64(b & 0x7F) << shift
            if b < 0x80 { return result }
            shift &+= 7
        }
    }

    @inline(__always)
    private mutating func u32Len(minElemBytes: Int = 1) throws -> Int {
        guard let n = Int(exactly: try u32()), n <= remaining / minElemBytes else {
            throw BatchReader.Invalid.wire
        }
        return n
    }

    @inline(__always)
    mutating func varLen(minElemBytes: Int = 1) throws -> Int {
        guard let n = Int(exactly: try varU32()), n <= remaining / minElemBytes else {
            throw BatchReader.Invalid.wire
        }
        return n
    }

    @inline(__always)
    private mutating func slice(_ len: Int) throws -> UnsafeBufferPointer<UInt8> {
        guard len >= 0, len <= remaining else { throw BatchReader.Invalid.wire }
        let start = offset
        offset &+= len
        if len == 0 { return UnsafeBufferPointer(start: nil, count: 0) }
        guard let base else { throw BatchReader.Invalid.wire }
        return UnsafeBufferPointer(start: base.advanced(by: start), count: len)
    }

    @inline(__always)
    private static func isAllAscii(_ span: UnsafeBufferPointer<UInt8>) -> Bool {
        guard let p = span.baseAddress else { return true }
        let n = span.count
        var i = 0
        while i &+ 16 <= n {
            let v = UnsafeRawPointer(p.advanced(by: i)).loadUnaligned(as: SIMD16<UInt8>.self)
            if (v .>= SIMD16<UInt8>(repeating: 128)) != SIMDMask<SIMD16<UInt8>.MaskStorage>(repeating: false) {
                return false
            }
            i &+= 16
        }
        var acc: UInt8 = 0
        while i < n {
            acc |= p[i]
            i &+= 1
        }
        return acc < 128
    }

    @inline(__always)
    private mutating func string() throws -> String {
        let len = try varLen(minElemBytes: 1)
        if len == 0 { return "" }
        let span = try slice(len)
        if Self.isAllAscii(span) {
            return String(decoding: span, as: UTF8.self)
        }
        guard let text = String(bytes: span, encoding: .utf8) else { throw BatchReader.Invalid.wire }
        return text
    }

    private mutating func sharedKey() throws -> String {
        let s = try string()
        return StyleCache.strings.share(s)
    }

    private mutating func u32Array() throws -> [UInt32] {
        let n = try varLen(minElemBytes: 4)
        if n == 0 { return [] }
        guard let base else { throw BatchReader.Invalid.wire }
        var out: [UInt32] = []
        out.reserveCapacity(n)
        var i = offset
        for _ in 0..<n {
            out.append(UInt32(littleEndian: UnsafeRawPointer(base.advanced(by: i)).loadUnaligned(as: UInt32.self)))
            i &+= 4
        }
        offset = i
        return out
    }

    private mutating func stringArray() throws -> [String] {
        let n = try varLen(minElemBytes: 1)
        if n == 0 { return [] }
        var out: [String] = []
        out.reserveCapacity(n)
        for _ in 0..<n { out.append(try string()) }
        return out
    }

    private mutating func jsonReader(_ len: Int) throws -> BatchReader {
        let span = try slice(len)
        return BatchReader(bytes: span, colorChannels: colorChannels, profileResolver: profileResolver)
    }

    mutating func rect4() throws -> CGRect {
        let x = try f32(), y = try f32(), w = try f32(), h = try f32()
        return CGRect(x: x, y: y, width: w, height: h)
    }

    package mutating func batch() throws -> Batch {
        guard count >= 14, let base, base[0] == 0xEB, base[1] == 0x01 else {
            throw BatchReader.Invalid.wire
        }
        offset = 2
        guard let opsOffset = Int(exactly: try u32()), opsOffset <= count else {
            throw BatchReader.Invalid.wire
        }
        let flags = try u32()
        let opt = try u32()

        let clock: Double? = (opt & (1 << 0) != 0) ? try f64() : nil
        let timerDueMs: Double? = (opt & (1 << 1) != 0) ? try f64() : nil
        let error: String? = (opt & (1 << 2) != 0) ? try string() : nil
        let rides: [UInt32] = (opt & (1 << 3) != 0) ? try u32Array() : []

        var timerWaits: [Double] = []
        if opt & (1 << 4) != 0 {
            let n = try varLen(minElemBytes: 8)
            timerWaits.reserveCapacity(n)
            for _ in 0..<n { timerWaits.append(try f64()) }
        }

        var nativeTimers: [NativeTimerWake]? = nil
        if opt & (1 << 5) != 0 {
            let n = try varLen(minElemBytes: 29)
            var list: [NativeTimerWake] = []
            list.reserveCapacity(n)
            for _ in 0..<n {
                let index = try u32()
                let generation = try u64()
                let due = try f64()
                let interval = try u32()
                let tolerance = try u32()
                let once = try u8() != 0
                guard due >= 0, interval > 0 else { throw BatchReader.Invalid.wire }
                list.append(NativeTimerWake(
                    index: index, generation: generation, due: due,
                    interval: interval, tolerance: tolerance, once: once
                ))
            }
            nativeTimers = list
        }

        let seq: (UInt64, UInt64)? = (opt & (1 << 6) != 0) ? (try u64(), try u64()) : nil
        let wakelock: Bool? = (opt & (1 << 7) != 0) ? (try u8() != 0) : nil
        let mustFinish: Bool? = (opt & (1 << 8) != 0) ? (try u8() != 0) : nil
        let deliveryHold: Bool? = (opt & (1 << 9) != 0) ? (try u8() != 0) : nil
        let budgetWarning: String? = (opt & (1 << 10) != 0) ? try string() : nil
        let live: String? = (opt & (1 << 11) != 0) ? try string() : nil
        let design: String? = (opt & (1 << 12) != 0) ? try string() : nil
        let alerts: [String] = (opt & (1 << 13) != 0) ? try stringArray() : []
        let journal: [String] = (opt & (1 << 14) != 0) ? try stringArray() : []
        let announced: [String] = (opt & (1 << 15) != 0) ? try stringArray() : []
        let canvasImages: [String] = (opt & (1 << 16) != 0) ? try stringArray() : []
        let canvasImagesDropped: [String] = (opt & (1 << 17) != 0) ? try stringArray() : []

        var windowState: [String: String]? = nil
        if opt & (1 << 18) != 0 {
            var r = try jsonReader(try varLen())
            windowState = try r.batchModes()
            try r.end()
        }
        var modes: [String: String]? = nil
        if opt & (1 << 19) != 0 {
            var r = try jsonReader(try varLen())
            modes = try r.batchModes()
            try r.end()
        }
        var orientation: OrientationRequest? = nil
        if opt & (1 << 20) != 0 {
            var r = try jsonReader(try varLen())
            orientation = try r.batchOrientation()
            try r.end()
        }
        var routeInspectors: [RouteInspector]? = nil
        if opt & (1 << 21) != 0 {
            var r = try jsonReader(try varLen())
            routeInspectors = try r.batchRouteInspectors()
            try r.end()
        }
        var rootTabs: [RootTabs]? = nil
        if opt & (1 << 22) != 0 {
            var r = try jsonReader(try varLen())
            rootTabs = try r.batchRootTabs()
            try r.end()
        }
        var segmentGroups: [SegmentGroup]? = nil
        if opt & (1 << 23) != 0 {
            var r = try jsonReader(try varLen())
            segmentGroups = try r.batchSegmentGroups()
            try r.end()
        }

        // Decode deduplicated style table ONCE per unique style (hitting StyleCache across batches).
        let styleCount = try varLen(minElemBytes: 1)
        var styles: [NodeStyle] = []
        if styleCount > 0 {
            styles.reserveCapacity(styleCount)
            for _ in 0..<styleCount {
                var r = try jsonReader(try varLen())
                styles.append(try r.style())
                try r.end()
            }
        }

        guard offset == opsOffset else { throw BatchReader.Invalid.wire }

        let opCount = try u32Len(minElemBytes: 1)
        var ops: [BatchOp] = []
        if opCount > 0 {
            ops.reserveCapacity(opCount)
            for _ in 0..<opCount {
                ops.append(try readOp(styles: styles))
            }
        }
        guard offset == count else { throw BatchReader.Invalid.wire }

        var result = Batch(
            ops: ops,
            timers: flags & (1 << 0) != 0,
            motion: flags & (1 << 1) != 0,
            clock: clock,
            error: error,
            timerDueMs: timerDueMs,
            pending: flags & (1 << 17) != 0,
            busy: flags & (1 << 19) != 0
        )
        result.canvas = flags & (1 << 2) != 0
        result.spatial = flags & (1 << 3) != 0
        result.frames = flags & (1 << 4) != 0
        result.presentOnly = flags & (1 << 5) != 0
        result.canvasOwed = flags & (1 << 6) != 0
        result.replacesTree = flags & (1 << 7) != 0
        result.layoutProvisional = flags & (1 << 8) != 0
        result.refused = flags & (1 << 9) != 0
        result.controls = flags & (1 << 10) != 0
        result.facts = flags & (1 << 11) != 0
        result.landing = flags & (1 << 12) != 0
        result.stored = flags & (1 << 13) != 0
        result.unchanged = flags & (1 << 14) != 0
        result.storeReadPending = flags & (1 << 15) != 0
        result.storeActivationPending = flags & (1 << 16) != 0
        result.requests = flags & (1 << 18) != 0
        result.unsupported = flags & (1 << 20) != 0
        result.waitContinue = flags & (1 << 21) != 0
        result.needsApply = flags & (1 << 22) != 0

        result.rides = rides
        result.timerWaits = timerWaits
        result.nativeTimers = nativeTimers
        result.seq = seq
        result.wakelock = wakelock
        result.mustFinish = mustFinish
        result.deliveryHold = deliveryHold
        result.budgetWarning = budgetWarning
        result.live = live
        result.design = design
        result.alerts = alerts
        result.journal = journal
        result.announced = announced
        result.canvasImages = canvasImages
        result.canvasImagesDropped = canvasImagesDropped
        result.windowState = windowState
        result.modes = modes
        result.orientation = orientation
        result.routeInspectors = routeInspectors
        result.rootTabs = rootTabs
        result.segmentGroups = segmentGroups
        return result
    }

    @inline(__always)
    private mutating func readPresentProperty() throws -> String {
        let tag = Int(try u8())
        if tag < Self.presentProperties.count { return Self.presentProperties[tag] }
        if tag == 0xFF { return try string() }
        throw BatchReader.Invalid.wire
    }

    private mutating func readOp(styles: [NodeStyle]) throws -> BatchOp {
        let code = try u8()
        switch code {
        case 0x01: // frame
            let id = try u32()
            var op = BatchOp(op: .frame, nodeID: id)
            op.x = try f32(); op.y = try f32(); op.w = try f32(); op.h = try f32()
            return op

        case 0x02: // present
            let id = try u32()
            var op = BatchOp(op: .present, nodeID: id)
            op.property = try readPresentProperty()
            op.x = try f64(); op.y = try f64()
            return op

        case 0x03: // present4
            let id = try u32()
            var op = BatchOp(op: .present, nodeID: id)
            op.property = try readPresentProperty()
            op.x = try f64(); op.y = try f64(); op.w = try f64(); op.h = try f64()
            return op

        case 0x04: // create
            let id = try u32()
            guard let styleIdx = Int(exactly: try u32()), styleIdx < styles.count else {
                throw BatchReader.Invalid.wire
            }
            let ktag = Int(try u8())
            let kind: String
            if ktag < Self.viewKinds.count { kind = Self.viewKinds[ktag] }
            else if ktag == 0xFF { kind = try string() }
            else { throw BatchReader.Invalid.wire }
            var op = BatchOp(op: .create, nodeID: id)
            op.kind = kind
            op.style = styles[styleIdx]
            let pcount = try u32Len(minElemBytes: 2)
            if pcount > 0 {
                var props = [String: String](minimumCapacity: pcount)
                for _ in 0..<pcount {
                    let k = try sharedKey()
                    props[k] = try string()
                }
                op.props = props
            }
            let hcount = try varLen(minElemBytes: 1)
            if hcount > 0 {
                var handlers = Set<String>(minimumCapacity: hcount)
                for _ in 0..<hcount { handlers.insert(try sharedKey()) }
                op.handlers = handlers
            }
            return op

        case 0x05: // style
            let id = try u32()
            guard let styleIdx = Int(exactly: try u32()), styleIdx < styles.count else {
                throw BatchReader.Invalid.wire
            }
            var op = BatchOp(op: .style, nodeID: id)
            op.style = styles[styleIdx]
            return op

        case 0x06: // props
            let id = try u32()
            var op = BatchOp(op: .props, nodeID: id)
            let scount = try u32Len(minElemBytes: 2)
            if scount > 0 {
                var props = [String: String](minimumCapacity: scount)
                for _ in 0..<scount {
                    let k = try sharedKey()
                    props[k] = try string()
                }
                op.props = props
            }
            let ccount = try varLen(minElemBytes: 1)
            if ccount > 0 {
                var clear: [String] = []
                clear.reserveCapacity(ccount)
                for _ in 0..<ccount { clear.append(try sharedKey()) }
                op.clear = clear
            }
            return op

        case 0x07: // children
            let id = try u32()
            var op = BatchOp(op: .children, nodeID: id)
            op.ids = try u32Array()
            return op

        case 0x08: // destroy
            return BatchOp(op: .destroy, nodeID: try u32())

        case 0x09: // renew
            return BatchOp(op: .renew, nodeID: try u32())

        case 0x0A: // roots
            var op = BatchOp(op: .roots)
            op.ids = try u32Array()
            return op

        case 0x0B: // rank
            let id = try u32()
            var op = BatchOp(op: .rank, nodeID: id)
            op.rank = try i64()
            return op

        case 0x0C: // content
            let id = try u32()
            let cflags = try u8()
            var op = BatchOp(op: .content, nodeID: id)
            if cflags & 2 != 0 {
                op.x = try f32(); op.y = try f32()
            }
            op.w = try f32(); op.h = try f32()
            if cflags & 1 != 0 {
                op.fitHeight = try f32()
            }
            return op

        case 0x0D: // fieldContent
            let id = try u32()
            let fflags = try u8()
            var op = BatchOp(op: .fieldContent, nodeID: id)
            if fflags & 1 != 0 {
                op.contentRect = try rect4()
                if fflags & 2 != 0 {
                    let mask = try u8()
                    var pad: [CGFloat?] = [nil, nil, nil, nil]
                    for i in 0..<4 where mask & (1 << i) != 0 {
                        pad[i] = CGFloat(try f32())
                    }
                    op.contentPadding = pad
                }
                if fflags & 4 != 0 { op.fieldCell = true }
            }
            return op

        case 0x0E: // layoutPromote
            let id = try u32()
            var op = BatchOp(op: .layoutPromote, nodeID: id)
            op.layoutParent = try u32()
            op.layoutFrame = try rect4()
            let ccount = try varLen(minElemBytes: 20)
            var children: [LayoutChildRecord] = []
            children.reserveCapacity(ccount)
            for _ in 0..<ccount {
                let cid = try u32()
                let rect = try rect4()
                children.append(LayoutChildRecord(id: cid, frame: rect))
            }
            op.layoutChildren = children
            op.layoutKeep = try u32Array()
            return op

        case 0x0F: // layoutHits
            let id = try u32()
            var op = BatchOp(op: .layoutHits, nodeID: id)
            let bcount = try varLen(minElemBytes: 21)
            if bcount > 0 {
                var boxes: [LayoutBoxRecord] = []
                boxes.reserveCapacity(bcount)
                for _ in 0..<bcount {
                    let mask = try u8()
                    let before: UInt32? = (mask & 1 != 0) ? try u32() : nil
                    let rect = try rect4()
                    let hitID = try u32()
                    let end: UInt32? = (mask & 2 != 0) ? try u32() : nil
                    boxes.append(LayoutBoxRecord(before: before, frame: rect, id: hitID, end: end))
                }
                op.layoutBoxes = boxes
            }
            return op

        case 0x10: // layoutHitsWithdrawn
            let id = try u32()
            var op = BatchOp(op: .layoutHitsWithdrawn, nodeID: id)
            op.withdrawnIDs = try u32Array()
            return op

        case 0x11: // paragraph
            let id = try u32()
            var op = BatchOp(op: .paragraph, nodeID: id)
            var r = try jsonReader(try varLen())
            op.runs = try r.array { try $0.inline() }
            try r.end()
            return op

        case 0x12: // collections (JSON payload)
            let tag = try u8()
            var op = BatchOp(op: .collections)
            var r = try jsonReader(try varLen())
            switch tag {
            case 0: op.collections = try r.linkedCollectionSnapshots()
            case 1: op.sectionTables = try r.array { try $0.value() }
            default: throw BatchReader.Invalid.wire
            }
            try r.end()
            return op

        case 0x13: // title
            let tflags = try u8()
            var op = BatchOp(op: .title)
            if tflags & 1 != 0 { op.title = try string() }
            op.edited = tflags & 2 != 0
            return op

        case 0x14: // roles
            var op = BatchOp(op: .roles)
            var r = try jsonReader(try varLen())
            op.style = try r.values()
            try r.end()
            return op

        case 0x15: // binary collections snapshots (length-framed so unlinked lists skip cleanly)
            var op = BatchOp(op: .collections)
            let payloadLen = try u32Len(minElemBytes: 1)
            let payload = try slice(payloadLen)
            if CoreExports.collectionSnapshots != nil {
                var sub = BinaryBatchReader(bytes: payload, colorChannels: colorChannels, profileResolver: profileResolver)
                op.collections = try sub.readCollectionSnapshots()
                guard sub.offset == sub.count else { throw BatchReader.Invalid.wire }
            }
            return op

        case 0x16: // binary simple static SVG scene
            let id = try u32()
            let payloadLen = try u32Len(minElemBytes: 1)
            let payload = try slice(payloadLen)
            var sub = BinaryBatchReader(bytes: payload, colorChannels: colorChannels, profileResolver: profileResolver)
            let data = Data(payload)
            let scene = try sub.readSimpleSvgScene(payload: data)
            guard sub.offset == sub.count else { throw BatchReader.Invalid.wire }
            var op = BatchOp(op: .svg, nodeID: id)
            op.payload["simple"] = scene
            return op

        case 0xFE: // raw JSON op (rare / adapter ops)
            var r = try jsonReader(try u32Len())
            let op = try r.batchOp()
            try r.end()
            return op

        default:
            throw BatchReader.Invalid.wire
        }
    }

    private mutating func readCollectionSnapshots() throws -> [CollectionSnapshot]? {
        let snapCount = try varLen(minElemBytes: 17)
        var out: [CollectionSnapshot] = []
        out.reserveCapacity(snapCount)
        var seenLists = Set<UInt32>(minimumCapacity: snapCount)
        var allValid = true
        for _ in 0..<snapCount {
            let view = try u32()
            let f1 = try u8()
            let f2 = try u8()
            let horizontal = f1 & (1 << 0) != 0
            let parent: UInt32? = (f1 & (1 << 1) != 0) ? try u32() : nil
            let pending = f1 & (1 << 2) != 0
            let seeking = f1 & (1 << 3) != 0
            let waiting = f1 & (1 << 4) != 0
            let live = f1 & (1 << 5) != 0
            let atEnd = f1 & (1 << 6) != 0
            let hasWindow = f1 & (1 << 7) != 0
            let hasCorrection = f2 & (1 << 0) != 0
            let hasRequest = f2 & (1 << 1) != 0
            let hasLastRequest = f2 & (1 << 2) != 0
            let hasFixed = f2 & (1 << 3) != 0
            let hasVisibleRange = f2 & (1 << 4) != 0

            let revision = try varU64()
            let sequence = try varU64()
            let itemCount = Int(clamping: try varU64())
            let extent = try f64()
            let request: UInt64 = hasRequest ? try varU64() : 0
            let lastRequest: UInt64 = hasLastRequest ? try varU64() : 0

            var window: CollectionSnapshot.Window? = nil
            if hasWindow {
                let b0 = try f64(), b1 = try f64()
                let r0 = try f64(), r1 = try f64()
                let v0 = try f64(), v1 = try f64()
                let e0 = try f64(), e1 = try f64()
                let m0 = try f64(), m1 = try f64()
                let mask = Int(try u8())
                let leadSeconds = try f64()
                let maxLead = try f64()
                var visibleRange: [Double]? = nil
                var visibleRangeMask = 0
                var visibleRangeValid = true
                if hasVisibleRange {
                    let vr0 = try f64(), vr1 = try f64()
                    let vMask = Int(try u8())
                    if vr0 <= vr1 && vMask <= 3 {
                        visibleRange = [vr0, vr1]
                        visibleRangeMask = vMask
                    } else {
                        visibleRangeValid = false
                    }
                }
                if mask <= 15 && b0 <= b1 && leadSeconds >= 0 && maxLead >= 0 && visibleRangeValid {
                    window = CollectionSnapshot.Window(
                        built: [b0, b1], retire: [r0, r1], reveal: [v0, v1],
                        edges: [e0, e1], margin: [m0, m1], mask: mask,
                        leadSeconds: leadSeconds, maxLead: maxLead,
                        visibleRange: visibleRange, visibleRangeMask: visibleRangeMask
                    )
                }
            }

            var fixed: [CollectionSnapshot.Fixed] = []
            if hasFixed {
                let fcount = try varLen(minElemBytes: 13)
                if fcount != 2 {
                    allValid = false
                    for _ in 0..<fcount {
                        _ = try u32()
                        _ = try f64()
                        _ = try u32Array()
                    }
                } else {
                    fixed.reserveCapacity(2)
                    for _ in 0..<2 {
                        let fview = try u32()
                        let fsize = try f64()
                        let roots = try u32Array()
                        if fview == 0 || fsize < 0 || abs(fsize) > Self.maxFloatMagnitude || roots.contains(0) {
                            allValid = false
                        }
                        fixed.append(CollectionSnapshot.Fixed(view: fview, roots: roots, epoch: 1, size: fsize))
                    }
                }
            }

            let rcount = try varLen(minElemBytes: 19)
            var rows: [CollectionSnapshot.Row] = []
            rows.reserveCapacity(rcount)
            for _ in 0..<rcount {
                let rview = try u32()
                let rroot = try u32()
                let rindex = Int(clamping: try varU64())
                let rsize = try f64()
                let repoch = try varU64()
                let rmeasured = try u8() != 0
                if rview == 0 || rroot == 0 || rsize < 0 || abs(rsize) > Self.maxFloatMagnitude {
                    allValid = false
                }
                rows.append(CollectionSnapshot.Row(
                    view: rview, root: rroot, epoch: repoch,
                    index: rindex, size: rsize, measured: rmeasured
                ))
            }

            var correction: CollectionSnapshot.Correction? = nil
            if hasCorrection {
                let cf = try u8()
                let cseq = try varU64()
                let coffset = try f64()
                let cfrom: Double? = (cf & 1 != 0) ? try f64() : nil
                if abs(coffset) > Self.maxFloatMagnitude || (cfrom.map { abs($0) > Self.maxFloatMagnitude } ?? false) {
                    allValid = false
                }
                correction = CollectionSnapshot.Correction(
                    sequence: cseq, offset: coffset, from: cfrom,
                    smooth: cf & 2 != 0, toEnd: cf & 4 != 0
                )
            }

            if view == 0 || parent == 0 || extent < 0 || abs(extent) > Self.maxFloatMagnitude
                || (!fixed.isEmpty && horizontal) || !seenLists.insert(view).inserted {
                allValid = false
            }
            if allValid {
                var seenRows = Set<UInt32>(minimumCapacity: rows.count + fixed.count)
                for r in rows where !seenRows.insert(r.view).inserted { allValid = false; break }
                for f in fixed where !seenRows.insert(f.view).inserted { allValid = false; break }
            }
            var snap = CollectionSnapshot(
                view: view, horizontal: horizontal, parent: parent, revision: revision,
                sequence: sequence, extent: extent, rows: rows, fixed: fixed,
                correction: correction, count: itemCount, pending: pending,
                seeking: seeking, waiting: waiting, request: request,
                lastRequest: lastRequest, window: window
            )
            snap.live = live
            snap.atEnd = atEnd
            out.append(snap)
        }
        return allValid ? out : nil
    }
}

extension Batch {
    package static func decodeWire(_ data: Data, resolver: AssetResolver? = nil, colorChannels: ((BatchValue, Bool) -> [Double]?)? = nil) -> Batch {
        data.withUnsafeBytes { decodeWire($0.bindMemory(to: UInt8.self), resolver: resolver, colorChannels: colorChannels) }
    }

    package static func decodeWire(_ bytes: UnsafeBufferPointer<UInt8>, resolver: AssetResolver? = nil, colorChannels: ((BatchValue, Bool) -> [Double]?)? = nil) -> Batch {
        if bytes.count >= 2, let base = bytes.baseAddress, base[0] == 0xEB, base[1] == 0x01 {
            var reader = BinaryBatchReader(bytes: bytes, colorChannels: colorChannels, profileResolver: resolver)
            do {
                return try reader.batch()
            } catch {
                return Batch(ops: [], timers: false, motion: false, clock: nil, error: "unreadable batch")
            }
        }
        var reader = BatchReader(bytes: bytes, colorChannels: colorChannels, profileResolver: resolver)
        do {
            let batch = try reader.batch()
            try reader.end()
            return batch
        } catch {
            return Batch(ops: [], timers: false, motion: false, clock: nil, error: "unreadable batch")
        }
    }
}

#if DEBUG
extension Runtime {
    func setObserveBatch(_ observer: ((Data, Batch) -> Void)?) {
        Owner.shared.syncOrLater {
            self._observeBatch = observer
            guard !self.destroyed else { return }
            let want: UInt32 = (self._forcedBinaryWire ?? (observer == nil)) ? 8 : 0
            if (self.launchModes & 8) != want {
                let bits = (self.launchModes & ~8) | want
                self.launchModes = bits
                _ = exact_launch_modes(self.rt, bits)
            }
        }
    }

    /// Explicitly toggle binary wire encoding (bit 3) for differential wire tests.
    package func setBinaryWireForTesting(_ enabled: Bool) {
        Owner.shared.syncOrLater {
            self._forcedBinaryWire = enabled
            guard !self.destroyed else { return }
            let want: UInt32 = enabled ? 8 : 0
            let bits = (self.launchModes & ~8) | want
            self.launchModes = bits
            _ = exact_launch_modes(self.rt, bits)
        }
    }
}
#endif
