// Custom public-API CoreText/CoreGraphics text decoration painting (LLP 1001):
// draws CSS Text Decoration 3/4 styles (`double`, `dotted`, `dashed`, `wavy`),
// explicit thicknesses (`from-font`, lengths, percentages) and explicit
// `text-underline-offset`. Solid `auto`-thickness decorations with `auto`
// offset stay on native CoreText attributes to preserve system skip-ink.
import CoreGraphics
import CoreText
import ExactCore
import Foundation
#if os(macOS)
import AppKit
#else
import UIKit
#endif

extension NSAttributedString.Key {
    static let exactDecoration = NSAttributedString.Key("ExactRunDecoration")
}

/// Custom decoration attribute attached to attributed-string runs when native
/// CoreText `.underlineStyle` / `.strikethroughStyle` cannot represent the
/// authored style, thickness or underline offset.
final class TextRunDecoration: NSObject, @unchecked Sendable {
    struct Stroke: Equatable {
        let style: TextDecorationStyle
        let color: CGColor
        let explicitColor: Bool
        let thickness: TextDecorationThickness
        let fontSize: CGFloat
        let boxId: UInt32
    }

    let underline: Stroke?
    let strike: Stroke?
    /// Resolved underline offset in points from the alphabetic baseline; nil is `auto`.
    let underlineOffset: CGFloat?

    init(underline: Stroke?, strike: Stroke?, underlineOffset: CGFloat?) {
        self.underline = underline
        self.strike = strike
        self.underlineOffset = underlineOffset
    }

    var colors: [CGColor] {
        var out: [CGColor] = []
        if let c = underline?.color { out.append(c) }
        if let c = strike?.color { out.append(c) }
        return out
    }

    override func isEqual(_ object: Any?) -> Bool {
        guard let other = object as? TextRunDecoration else { return false }
        return underline == other.underline && strike == other.strike && underlineOffset == other.underlineOffset
    }

    override var hash: Int {
        var h = Hasher()
        h.combine(underline?.style); h.combine(underline?.thickness); h.combine(underline?.fontSize); h.combine(underline?.boxId)
        h.combine(strike?.style); h.combine(strike?.thickness); h.combine(strike?.fontSize); h.combine(strike?.boxId)
        h.combine(underlineOffset)
        return h.finalize()
    }

    static func of(_ run: CTRun) -> TextRunDecoration? {
        (CTRunGetAttributes(run) as NSDictionary)[NSAttributedString.Key.exactDecoration] as? TextRunDecoration
    }
}

enum TextDecorationPaint {
    enum Pass {
        /// Underlines: painted before glyphs (CSS Text Decoration 3 §5.1).
        case under
        /// Line-throughs: painted after glyphs (CSS Text Decoration 3 §5.1).
        case over
    }

    private struct Span {
        var lo: CGFloat
        var hi: CGFloat
        let centerY: CGFloat
        let thickness: CGFloat
        let stroke: TextRunDecoration.Stroke
    }

    /// Resolves `(centerY, thickness)` in y-up CoreText line space for one run's stroke.
    private static func metrics(for stroke: TextRunDecoration.Stroke, font: CTFont,
                                underlineOffset: CGFloat?, isUnderline: Bool) -> (centerY: CGFloat, thickness: CGFloat)? {
        let runSize = CTFontGetSize(font)
        let basis = stroke.fontSize > 0 ? stroke.fontSize : runSize
        let fontThickness = CTFontGetUnderlineThickness(font)
        guard let thickness = stroke.thickness.resolve(fontSize: basis, fontThickness: fontThickness) else { return nil }
        let centerY: CGFloat
        if isUnderline {
            if let off = underlineOffset {
                // CSS Text Decoration 4 §2.5: positive length moves downward from the baseline.
                centerY = -off - thickness / 2
            } else {
                let pos = CTFontGetUnderlinePosition(font)
                centerY = pos < 0 ? pos : -(max(1, thickness) + thickness / 2)
            }
        } else {
            let xHeight = CTFontGetXHeight(font)
            centerY = xHeight > 0 ? xHeight / 2 : runSize * 0.28
        }
        return (centerY, thickness)
    }

    /// Vertical `(minY, maxY)` of a drawn stroke in either y-up (`yUp: true`) or y-down space.
    static func verticalExtent(centerY: CGFloat, thickness: CGFloat, style: TextDecorationStyle,
                               isUnderline: Bool, yUp: Bool) -> (minY: CGFloat, maxY: CGFloat) {
        let half = thickness / 2
        switch style {
        case .solid, .dotted, .dashed:
            return (centerY - half, centerY + half)
        case .double:
            let step = thickness + max(1, thickness)
            if isUnderline {
                let second = centerY + (yUp ? -step : step)
                return (min(centerY, second) - half, max(centerY, second) + half)
            } else {
                let shift = step / 2
                return (centerY - shift - half, centerY + shift + half)
            }
        case .wavy:
            let amp = max(1.0, thickness * 1.25)
            return (centerY - amp - half, centerY + amp + half)
        }
    }

    /// Trailing collapsible whitespace clip `[start, end]` in line coordinates.
    private static func lineClip(_ line: CTLine, runs: [CTRun]) -> (start: CGFloat, end: CGFloat) {
        let rtlBase = runs.first.flatMap {
            (CTRunGetAttributes($0) as NSDictionary)[NSAttributedString.Key.paragraphStyle] as? NSParagraphStyle
        }?.baseWritingDirection == .rightToLeft
        let trailing = CGFloat(CTLineGetTrailingWhitespaceWidth(line))
        let start = rtlBase && trailing > 0 ? 0 : -CGFloat.infinity
        let end = !rtlBase && trailing > 0 ? CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)) - trailing : CGFloat.infinity
        return (start, end)
    }

    /// Collects merged contiguous horizontal spans for `pass` across `selected` runs (or all runs of `line`).
    private static func spans(of line: CTLine, runs selected: [CTRun]? = nil, pass: Pass) -> [Span] {
        let allRuns = CTLineGetGlyphRuns(line) as! [CTRun]
        let target = selected ?? allRuns
        guard target.contains(where: { TextRunDecoration.of($0) != nil }) else { return [] }
        let (clipStart, clipEnd) = lineClip(line, runs: allRuns)
        let isUnderline = pass == .under
        var raw: [Span] = []
        for run in target {
            let attributes = CTRunGetAttributes(run) as NSDictionary
            if attributes[NSAttributedString.Key.exactHidden] as? Bool == true { continue }
            guard let deco = attributes[NSAttributedString.Key.exactDecoration] as? TextRunDecoration,
                  let stroke = isUnderline ? deco.underline : deco.strike,
                  stroke.color.alpha > 0,
                  let fontRef = attributes[kCTFontAttributeName],
                  let (lo0, hi0, _) = TextLinePaint.glyphSpan(run) else { continue }
            let lo = max(lo0, clipStart), hi = min(hi0, clipEnd)
            guard hi > lo,
                  let (centerY, thickness) = metrics(for: stroke, font: fontRef as! CTFont,
                                                     underlineOffset: deco.underlineOffset, isUnderline: isUnderline)
            else { continue }
            raw.append(Span(lo: lo, hi: hi, centerY: centerY, thickness: thickness, stroke: stroke))
        }
        guard raw.count > 1 else { return raw }
        var merged: [Span] = []
        for span in raw {
            if let last = merged.indices.last,
               merged[last].stroke == span.stroke,
               abs(merged[last].centerY - span.centerY) <= 0.25,
               abs(merged[last].thickness - span.thickness) <= 0.25,
               span.lo <= merged[last].hi + 0.5 && span.hi >= merged[last].lo - 0.5 {
                merged[last].lo = min(merged[last].lo, span.lo)
                merged[last].hi = max(merged[last].hi, span.hi)
            } else {
                merged.append(span)
            }
        }
        return merged
    }

    /// Draws custom decorations in a y-up CoreText line context (`TextLinePaint.draw`).
    static func draw(_ line: CTLine, runs: [CTRun]? = nil, in ctx: CGContext, pass: Pass) {
        let isUnderline = pass == .under
        for span in spans(of: line, runs: runs, pass: pass) {
            strokeLine(in: ctx, from: span.lo, to: span.hi, centerY: span.centerY,
                       thickness: span.thickness, style: span.stroke.style,
                       color: span.stroke.color, yUp: true, isUnderline: isUnderline)
        }
    }

    /// Y-down bounding box of all custom decorations on `line` placed at `origin`, or `.null`.
    static func reach(_ line: CTLine, at origin: CGPoint) -> CGRect {
        var box = CGRect.null
        for pass in [Pass.under, Pass.over] {
            let isUnderline = pass == .under
            for span in spans(of: line, pass: pass) {
                let (minY, maxY) = verticalExtent(centerY: span.centerY, thickness: span.thickness,
                                                  style: span.stroke.style, isUnderline: isUnderline, yUp: true)
                let rect = CGRect(x: origin.x + span.lo, y: origin.y - maxY,
                                  width: span.hi - span.lo, height: maxY - minY)
                box = box.union(rect)
            }
        }
        return box
    }

    /// Y-up vertical reach of custom decorations on `run` (for `TextLinePaint.extent`).
    static func verticalReach(_ run: CTRun) -> (minY: CGFloat, maxY: CGFloat)? {
        let attributes = CTRunGetAttributes(run) as NSDictionary
        guard let deco = attributes[NSAttributedString.Key.exactDecoration] as? TextRunDecoration,
              let fontRef = attributes[kCTFontAttributeName] else { return nil }
        let font = fontRef as! CTFont
        var lo = CGFloat.infinity, hi = -CGFloat.infinity
        if let u = deco.underline, let (y, t) = metrics(for: u, font: font, underlineOffset: deco.underlineOffset, isUnderline: true) {
            let ext = verticalExtent(centerY: y, thickness: t, style: u.style, isUnderline: true, yUp: true)
            lo = min(lo, ext.minY); hi = max(hi, ext.maxY)
        }
        if let s = deco.strike, let (y, t) = metrics(for: s, font: font, underlineOffset: nil, isUnderline: false) {
            let ext = verticalExtent(centerY: y, thickness: t, style: s.style, isUnderline: false, yUp: true)
            lo = min(lo, ext.minY); hi = max(hi, ext.maxY)
        }
        return lo <= hi ? (lo, hi) : nil
    }

    /// Draws one horizontal decoration segment in either y-up (`CTLine`) or y-down (`FieldDecorations`) space.
    static func strokeLine(in ctx: CGContext, from x0: CGFloat, to x1: CGFloat, centerY: CGFloat,
                           thickness t: CGFloat, style: TextDecorationStyle, color: CGColor,
                           yUp: Bool, isUnderline: Bool) {
        let width = x1 - x0
        guard width > 0, t > 0, color.alpha > 0 else { return }
        let clip = ctx.boundingBoxOfClipPath
        guard !clip.isNull, !clip.isEmpty else { return }
        let hasClipX = clip.minX.isFinite && clip.maxX.isFinite
        let clipLeft = hasClipX ? clip.minX : x0
        let clipRight = hasClipX ? clip.maxX : x1
        ctx.saveGState()
        defer { ctx.restoreGState() }
        let half = t / 2
        switch style {
        case .solid:
            if hasClipX && (x1 < clipLeft || x0 > clipRight) { return }
            ctx.setFillColor(color)
            ctx.fill(CGRect(x: x0, y: centerY - half, width: width, height: t))
        case .double:
            if hasClipX && (x1 < clipLeft || x0 > clipRight) { return }
            ctx.setFillColor(color)
            let step = t + max(1, t)
            if isUnderline {
                let second = centerY + (yUp ? -step : step)
                ctx.fill(CGRect(x: x0, y: centerY - half, width: width, height: t))
                ctx.fill(CGRect(x: x0, y: second - half, width: width, height: t))
            } else {
                let shift = step / 2
                ctx.fill(CGRect(x: x0, y: centerY - shift - half, width: width, height: t))
                ctx.fill(CGRect(x: x0, y: centerY + shift - half, width: width, height: t))
            }
        case .dashed:
            ctx.setFillColor(color)
            let dash = max(2, 3 * t)
            let gap = max(1, 2 * t)
            let pitch = dash + gap
            var x = x0
            if hasClipX, clipLeft - dash > x {
                x += ceil((clipLeft - dash - x) / pitch) * pitch
            }
            let limit = hasClipX ? min(x1, clipRight) : x1
            while x < limit {
                let w = min(dash, x1 - x)
                if w > 0 { ctx.fill(CGRect(x: x, y: centerY - half, width: w, height: t)) }
                x += pitch
            }
        case .dotted:
            ctx.setFillColor(color)
            ctx.clip(to: CGRect(x: x0, y: centerY - half - 1, width: width, height: t + 2))
            if width <= t {
                let diameter = min(width, t)
                let radius = diameter / 2
                let cx = (x0 + x1) / 2
                if diameter > 0, !hasClipX || (cx + radius >= clipLeft && cx - radius <= clipRight) {
                    ctx.fillEllipse(in: CGRect(x: cx - radius, y: centerY - radius, width: diameter, height: diameter))
                }
            } else {
                let pitch = max(2, 2 * t)
                var cx = x0 + half
                if hasClipX, clipLeft - half > cx {
                    cx += ceil((clipLeft - half - cx) / pitch) * pitch
                }
                let limit = hasClipX ? min(x1, clipRight) : x1
                while cx - half < limit {
                    ctx.fillEllipse(in: CGRect(x: cx - half, y: centerY - half, width: t, height: t))
                    cx += pitch
                }
            }
        case .wavy:
            let amp = max(1.0, t * 1.25)
            let halfPeriod = max(2.5, 2.5 * amp)
            let period = 2 * halfPeriod
            let cp = halfPeriod * 0.3634
            let pad = halfPeriod + t
            var x = x0
            if hasClipX, clipLeft - pad > x0 {
                x = x0 + floor((clipLeft - pad - x0) / period) * period
            }
            let limit = hasClipX ? min(x1 + halfPeriod, clipRight + pad) : x1 + halfPeriod
            guard x < limit else { return }
            ctx.clip(to: CGRect(x: x0, y: centerY - amp - t, width: width, height: (amp + t) * 2))
            ctx.setStrokeColor(color)
            ctx.setLineWidth(t)
            ctx.setLineCap(.round)
            ctx.setLineJoin(.round)
            ctx.beginPath()
            var sign: CGFloat = yUp ? 1 : -1
            ctx.move(to: CGPoint(x: x, y: centerY + sign * amp))
            while x < limit {
                let nx = x + halfPeriod
                let y0 = centerY + sign * amp
                let y1 = centerY - sign * amp
                ctx.addCurve(to: CGPoint(x: nx, y: y1),
                             control1: CGPoint(x: x + cp, y: y0),
                             control2: CGPoint(x: nx - cp, y: y1))
                x = nx
                sign = -sign
            }
            ctx.strokePath()
        }
    }
}
