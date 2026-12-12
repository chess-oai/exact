// @ref LLP 1044.000 §6 S1 — textual descendants are paragraph values.
import Foundation
import CoreText

package struct InlineText {
    package let id: UInt32
    package let parent: UInt32
    package let props: [String: String]
    package let lightRun: Run
    package let darkColor: [Double]?
    package let darkBackground: [Double]?
    package let colorRef: BatchValue?
    package let backgroundRef: BatchValue?
    /// Its border's colours as the wire carries them, top, right, bottom,
    /// left, resolved with the run's appearance (`Run.border`).
    package let borderColors: [BatchValue?]
    /// Its `color` is one its author fixed (`BatchValue.fixesInk`).
    package let fixedInk: Bool
    package let paint: RunPaintRows
    package let hasSchemeColor: Bool

    package let handlers: Set<String>
    package let paints: Bool
    /// Its presented `opacity` times its enclosing runs': it has no layer,
    /// so its paint group is composited at this alpha (CSS Color 3 §3.2).
    package let opacity: Double
    /// CSS `user-select: all` on the run: a selection that takes part of its
    /// text takes all of it (`TextSelection.atom`).
    package let selectsAll: Bool
    /// CSS `outline: none` on the run (LLP 1104 D6): a focused link or
    /// `tabindex` run draws no ring.
    package let outlineNone: Bool
    /// An image's box (LLP 1011.002) with `visibility: visible`: its label is
    /// read. The box itself draws no ink either way.
    package let boxShown: Bool
    /// `-exact-hit-slop` reaching past each line box of this run (zero when
    /// unset, clipped by the run's own overflow, or on an inline image box).
    package let hitSlop: InlineHitSlop
    /// Computed `pointer-events` when sent (`true` for `auto`, `false` for
    /// `none`); `nil` inherits the owning paragraph's `pointer-events`.
    package let pointerEvents: Bool?
    /// Whether this run has positive hit slop.
    package var hasHitSlop: Bool { !hitSlop.isEmpty }
    /// Its computed `visibility` is not `visible`: its text is no target
    /// (`inlineTarget`), though it hears a visible run's click inside it.
    package var hidden: Bool { lightRun.hidden }
    package var range: NSRange = NSRange(location: 0, length: 0)

    package init(id: UInt32, parent: UInt32, props: [String: String], style: InlineStyle,
         handlers: Set<String>, paints: Bool, opacity: Double = 1) {
        self.id = id; self.parent = parent; self.props = props
        var value = style.run
        value.text = props["text"] ?? ""
        // Its border's widths as its line counts them ("top right bottom left").
        if let widths = props["inlineBorder"]?.split(separator: " ").compactMap({ Float($0) }), widths.count == 4 {
            value.border = InlineBorder(widths: widths.map { CGFloat($0) },
                                        colors: style.borderColors.map { $0?.fallbackChannels(dark: false) ?? [0, 0, 0, 0] },
                                        styles: style.borderStyles)
        }
        if value.background != nil || style.backgroundRef != nil || value.border != nil { value.backgroundBox = id } else { value.backgroundRadii = [] }
        value.href = props["href"] ?? ""
        // The room its inline boxes take beside its text, as the kernel measured it ("start end").
        if let edges = props["inlineEdges"]?.split(separator: " ").compactMap({ Float($0) }), edges.count == 2 {
            value.inlineStart = CGFloat(edges[0]); value.inlineEnd = CGFloat(edges[1])
        }
        if let clone = props["inlineCloneEdges"]?.split(separator: " ").compactMap({ Float($0) }), clone.count == 4 {
            value.cloneEdges = InlineCloneEdges(start: CGFloat(clone[0]), end: CGFloat(clone[1]), joinStart: CGFloat(clone[2]), joinEnd: CGFloat(clone[3]))
        }
        value.boxDecorationBreakClone = style.boxDecorationBreakClone
        value.cloneReaches = InlineCloneReach.parse(props["inlineCloneReaches"])
        // Its padding box's reach past its text, which its background covers ("start end above below").
        if let pad = props["inlinePad"]?.split(separator: " ").compactMap({ Float($0) }), pad.count == 4 {
            value.backgroundBefore = CGFloat(pad[0]); value.backgroundAfter = CGFloat(pad[1])
            value.backgroundAbove = CGFloat(pad[2]); value.backgroundBelow = CGFloat(pad[3])
        }
        // An image in the text is its box, with no ink or paint of its own (LLP 1011.002).
        boxShown = props["inlineBoxHidden"] != "true"
        if let box = InlineBox(prop: props["inlineBox"]) {
            value.box = box; value.hidden = true
            value.background = nil; value.backgroundBox = 0; value.backgroundRadii = []; value.border = nil
            value.decoration = ""; value.decorationSpec = RunDecoration(); value.shadow = nil; value.stroke = nil
        }
        lightRun = value
        darkColor = style.darkColor
        darkBackground = style.darkBackground
        colorRef = style.colorRef; backgroundRef = style.backgroundRef
        borderColors = style.borderColors
        fixedInk = style.fixedInk
        paint = style.paint
        hasSchemeColor = style.paired || style.paint.paired
        selectsAll = style.selectsAll
        outlineNone = style.outlineNone
        let clips = style.clipsOverflowX || style.clipsOverflowY
        hitSlop = value.box != nil || clips
            ? .zero
            : InlineHitSlop(top: style.hitSlop[0], right: style.hitSlop[1], bottom: style.hitSlop[2], left: style.hitSlop[3])
        pointerEvents = style.pointerEvents.map { $0 != "none" }
        self.handlers = handlers; self.paints = paints; self.opacity = opacity
    }

    package func opacityGroups(in byId: [UInt32: InlineText]) -> [InlineOpacity] {
        var chain = [self], up = byId[parent]
        while let run = up { chain.append(run); up = byId[run.parent] }
        var previous = 1.0, groups: [InlineOpacity] = []
        for run in chain.reversed() {
            if previous > 0, run.opacity != previous {
                groups.append(InlineOpacity(box: run.id, alpha: run.opacity / previous))
            }
            previous = run.opacity
        }
        return groups
    }

    package var text: String { lightRun.text }
    /// A run with an `href`: the web's `<a>` in its paragraph.
    package var isLink: Bool { !(props["href"] ?? "").isEmpty }

}

public struct InlineOpacity: Hashable {
    public var box: UInt32
    public var alpha: Double
    public init(box: UInt32, alpha: Double) { self.box = box; self.alpha = alpha }
}

/// A box with a background or a border around a run's own
/// (`Run.background`), which paints under it: its colour (clear for none),
/// node, `border-radius`, padding box's reach past its first and last
/// characters and above and below its text, and border, as the run's own
/// fields.
package struct OuterBackground: Hashable {
    package var opacity: [InlineOpacity] = []
    package var color: [Double]
    package var box: UInt32
    package var radii: [InlineRadius]
    package var before: CGFloat, after: CGFloat
    package var above: CGFloat = 0, below: CGFloat = 0
    package var border: InlineBorder?
    package var clone: Bool = false
    package init(color: [Double], box: UInt32, radii: [InlineRadius], before: CGFloat, after: CGFloat,
                 above: CGFloat = 0, below: CGFloat = 0, border: InlineBorder? = nil, opacity: [InlineOpacity] = [], clone: Bool = false) {
        self.opacity = opacity
        self.color = color; self.box = box; self.radii = radii; self.before = before; self.after = after
        self.above = above; self.below = below; self.border = border; self.clone = clone
    }
}

/// An inline box's border, top, right, bottom and left: the widths its line
/// counts, its colours' channels and its styles (`solid`, `dashed`, …), which
/// paint on each of its fragments over its background (CSS 2 §8.6).
package struct InlineBorder: Hashable {
    package var widths: [CGFloat]
    package var colors: [[Double]]
    package var styles: [String]
    package init(widths: [CGFloat], colors: [[Double]], styles: [String]) {
        self.widths = widths; self.colors = colors; self.styles = styles
    }
}

/// One corner of an inline box's `border-radius`: px plus a percentage, or
/// a `calc()`, of the fragment's width across and its height down.
package struct InlineRadius: Hashable {
    package var px: Double = 0
    package var pct: Double = 0
    package var calc: CalculatedLength?
    package init(px: Double = 0, pct: Double = 0) { self.px = px; self.pct = pct }
    /// A radius row as the wire carries it.
    package init(_ value: BatchValue) {
        switch value {
        case .number(let n): px = n
        case .calculation(let c): calc = c
        case .object(let o):
            if let c = CalculatedLength(o) { calc = c } else { px = o["px"]?.number ?? 0; pct = o["pct"]?.number ?? 0 }
        default: break
        }
    }
    package var isZero: Bool { px == 0 && pct == 0 && calc == nil }
    package func length(basis: CGFloat) -> CGFloat {
        max(0, calc?.length(basis: basis) ?? CGFloat(px) + CGFloat(pct) * basis / 100)
    }
    package static func == (a: InlineRadius, b: InlineRadius) -> Bool { a.px == b.px && a.pct == b.pct && a.calc == b.calc }
    package func hash(into hasher: inout Hasher) {
        hasher.combine(px); hasher.combine(pct); hasher.combine(calc?.expression); hasher.combine(calc?.environment)
    }
}

/// `-exact-hit-slop` on an inline run: nonnegative top, right, bottom and left
/// lengths growing each of the run's line boxes (`InlineText.hitSlop`).
package struct InlineHitSlop: Equatable, Hashable {
    package var top: CGFloat = 0
    package var right: CGFloat = 0
    package var bottom: CGFloat = 0
    package var left: CGFloat = 0
    package static let zero = InlineHitSlop()
    package var isEmpty: Bool { top <= 0 && right <= 0 && bottom <= 0 && left <= 0 }
    package func grow(_ rect: CGRect) -> CGRect {
        CGRect(x: rect.minX - left, y: rect.minY - top,
               width: rect.width + left + right, height: rect.height + top + bottom)
    }
}

// Resolved while reading a paragraph; no dictionary of unused layout rows.
package struct InlineStyle {
    package init() {}
    package var run = Run(text: "", size: 16, weight: 400, family: 0, italic: false, lineHeight: nil, letterSpacing: 0)
    package var darkColor: [Double]?
    package var darkBackground: [Double]?
    /// A platform colour by name, resolved when the run is read (LLP 1095 D5).
    package var colorRef: BatchValue?
    package var backgroundRef: BatchValue?
    /// The border's colours and styles, top, right, bottom, left (`InlineBorder`).
    package var borderColors: [BatchValue?] = [nil, nil, nil, nil]
    package var borderStyles = ["solid", "solid", "solid", "solid"]
    /// Whether `color` is one its author fixed, not a platform colour by name.
    package var fixedInk = false
    /// `text-shadow` and `-webkit-text-stroke`, computed for the run (LLP 1077).
    package var paint = RunPaintRows()
    package var paired = false
    /// `user-select: all` (`InlineText.selectsAll`).
    package var selectsAll = false
    /// `outline: none` (`InlineText.outlineNone`).
    package var outlineNone = false
    /// `box-decoration-break: clone` (`Run.boxDecorationBreakClone`, LLP 1093 §5).
    package var boxDecorationBreakClone = false
    /// `-exact-hit-slop`, top, right, bottom, left (`InlineText.hitSlop`).
    package var hitSlop: [CGFloat] = [0, 0, 0, 0]
    /// `pointer-events` when sent on the run (`InlineText.pointerEvents`).
    package var pointerEvents: String?
    /// Non-`visible` overflow on the run clips its own hit slop.
    package var clipsOverflowX = false
    package var clipsOverflowY = false
}

