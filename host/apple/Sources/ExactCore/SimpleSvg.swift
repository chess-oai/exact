// Typed representation and binary decoder for `OP_SVG_SIMPLE` (`0x16`),
// paired with `host/apple/src/svg_bin.rs`. Static shape-only SVG scenes
// bypass JSON parsing, `[String: Any]` dictionaries, and dynamic digest walks.
import CoreGraphics
import Foundation

package enum SimpleSvgPaint: Equatable {
    case none
    case fixed(UInt8, UInt8, UInt8, UInt8)
    case lightDark(UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8)

    package var isSet: Bool {
        if case .none = self { return false }
        return true
    }

    private static let srgb = CGColorSpace(name: CGColorSpace.sRGB)!

    package func cgColor(dark: Bool) -> CGColor? {
        let r: UInt8, g: UInt8, b: UInt8, a: UInt8
        switch self {
        case .none:
            return nil
        case .fixed(let rr, let gg, let bb, let aa):
            (r, g, b, a) = (rr, gg, bb, aa)
        case .lightDark(let lr, let lg, let lb, let la, let dr, let dg, let db, let da):
            (r, g, b, a) = dark ? (dr, dg, db, da) : (lr, lg, lb, la)
        }
        return CGColor(colorSpace: Self.srgb, components: [
            CGFloat(r) / 255.0, CGFloat(g) / 255.0, CGFloat(b) / 255.0, CGFloat(a) / 255.0,
        ])
    }
}

package struct SimpleSvgShape {
    package let uid: Int
    package let node: UInt32
    package let digest: UInt64
    package let opacity: Float
    package let position: CGPoint
    package let fill: SimpleSvgPaint
    package let stroke: SimpleSvgPaint
    package let lineWidth: CGFloat
    package let lineCap: UInt8
    package let lineJoin: UInt8
    package let miterLimit: CGFloat
    package let evenOdd: Bool
    package let passes: Bool
    package let pressable: Bool
    package let hoverable: Bool
    package let hitFill: Bool
    package let hitStroke: Bool
    package let hitBounds: Bool
    package let segOffset: Int
    package let segCount: Int
}

package struct SimpleSvgScene {
    package let box: CGRect
    package let clip: Bool
    package let view: CGAffineTransform?
    package let shapes: [SimpleSvgShape]
    /// Raw `OP_SVG_SIMPLE` payload kept so path segments decode on demand on cache miss only.
    package let payload: Data

    package func makePath(for shape: SimpleSvgShape) -> CGPath {
        let path = CGMutablePath()
        guard shape.segCount > 0 else { return path }
        payload.withUnsafeBytes { raw in
            guard let base = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return }
            var off = shape.segOffset
            @inline(__always) func readF32() -> CGFloat {
                let bits = UInt32(littleEndian: UnsafeRawPointer(base.advanced(by: off)).loadUnaligned(as: UInt32.self))
                off &+= 4
                return CGFloat(Float(bitPattern: bits))
            }
            for _ in 0..<shape.segCount {
                let cmd = base[off]
                off &+= 1
                switch cmd {
                case 0:
                    let x = readF32(), y = readF32()
                    path.move(to: CGPoint(x: x, y: y))
                case 1:
                    let x = readF32(), y = readF32()
                    path.addLine(to: CGPoint(x: x, y: y))
                case 2:
                    let a = readF32(), b = readF32(), c = readF32(), d = readF32(), x = readF32(), y = readF32()
                    path.addCurve(to: CGPoint(x: x, y: y), control1: CGPoint(x: a, y: b), control2: CGPoint(x: c, y: d))
                default:
                    path.closeSubpath()
                }
            }
        }
        return path
    }
}

extension BinaryBatchReader {
    mutating func readSimpleSvgPaint() throws -> SimpleSvgPaint {
        switch try u8() {
        case 0:
            return .none
        case 1:
            return .fixed(try u8(), try u8(), try u8(), try u8())
        case 2:
            return .lightDark(
                try u8(), try u8(), try u8(), try u8(),
                try u8(), try u8(), try u8(), try u8()
            )
        default:
            throw BatchReader.Invalid.wire
        }
    }

    mutating func readSimpleSvgScene(payload: Data) throws -> SimpleSvgScene {
        let flags = try u8()
        let clip = (flags & 1) != 0
        let hasView = (flags & 2) != 0
        let box = try rect4()
        let view: CGAffineTransform? = hasView
            ? CGAffineTransform(
                a: try f32(), b: try f32(), c: try f32(),
                d: try f32(), tx: try f32(), ty: try f32()
            )
            : nil
        let shapeCount = try varLen(minElemBytes: 18)
        var shapes: [SimpleSvgShape] = []
        shapes.reserveCapacity(shapeCount)
        for _ in 0..<shapeCount {
            guard let uid = Int(exactly: try varU64()) else { throw BatchReader.Invalid.wire }
            let node = try u32()
            let digest = try u64()
            let sflags = try u8()
            let hasPos = (sflags & (1 << 0)) != 0
            let evenOdd = (sflags & (1 << 1)) != 0
            let rawPasses = (sflags & (1 << 2)) != 0
            let rawHitFill = (sflags & (1 << 3)) != 0
            let rawHitStroke = (sflags & (1 << 4)) != 0
            let hitBounds = rawPasses && rawHitFill && rawHitStroke
            let passes = rawPasses && !hitBounds
            let hitFill = !hitBounds && rawHitFill
            let hitStroke = !hitBounds && rawHitStroke
            let hasStroke = (sflags & (1 << 5)) != 0
            let pressable = (sflags & (1 << 6)) != 0
            let hoverable = (sflags & (1 << 7)) != 0

            let opacity = Float(try f32())
            let position = hasPos ? CGPoint(x: try f32(), y: try f32()) : .zero
            let fill = try readSimpleSvgPaint()
            let stroke: SimpleSvgPaint = hasStroke ? try readSimpleSvgPaint() : .none
            let lineCap: UInt8
            let lineJoin: UInt8
            let lineWidth: CGFloat
            let miterLimit: CGFloat
            if hasStroke || hitStroke {
                let strokeStyle = try u8()
                lineCap = min(strokeStyle & 3, 2)
                lineJoin = min((strokeStyle >> 2) & 3, 2)
                lineWidth = CGFloat(try f32())
                miterLimit = CGFloat(try f32())
            } else {
                lineCap = 0
                lineJoin = 0
                lineWidth = 0
                miterLimit = 4
            }
            let segCount = try varLen(minElemBytes: 1)
            let segOffset = currentOffset
            // Validate every segment's tag, length, and finite coordinates up front.
            for _ in 0..<segCount {
                switch try u8() {
                case 0, 1:
                    _ = try f32(); _ = try f32()
                case 2:
                    _ = try f32(); _ = try f32()
                    _ = try f32(); _ = try f32()
                    _ = try f32(); _ = try f32()
                case 3:
                    break
                default:
                    throw BatchReader.Invalid.wire
                }
            }
            shapes.append(SimpleSvgShape(
                uid: uid, node: node, digest: digest, opacity: opacity, position: position,
                fill: fill, stroke: stroke, lineWidth: lineWidth, lineCap: lineCap, lineJoin: lineJoin,
                miterLimit: miterLimit, evenOdd: evenOdd, passes: passes, pressable: pressable,
                hoverable: hoverable, hitFill: hitFill, hitStroke: hitStroke, hitBounds: hitBounds,
                segOffset: segOffset, segCount: segCount
            ))
        }
        return SimpleSvgScene(box: box, clip: clip, view: view, shapes: shapes, payload: payload)
    }
}
