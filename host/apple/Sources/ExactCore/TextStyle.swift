import Foundation

/// The metric half of a node's paragraph, shared by every Apple presentation.
package enum TextStyle {
    /// Natural text (LLP 1060.000 D3): the kernel says so beside the style.
    package static func isNatural(_ style: NodeStyle) -> Bool {
        if case .bool(true)? = style["direction_natural"] { return true }
        return false
    }
    package static func alignment(_ style: NodeStyle) -> Int {
        let rtl = style["direction"]?.string == "rtl"
        switch style["text_align"]?.string {
        case "left": return 0
        case "center": return 1
        case "right": return 2
        case "justify": return 3
        case "end": return rtl ? 0 : 2
        default: return rtl ? 2 : 0
        }
    }
    /// Multiply in Double, then round to the kernel's f32 points.
    package static func lineHeight(ratio: Double, size: CGFloat) -> CGFloat {
        CGFloat(Float(ratio * Double(Float(size))))
    }

    package static func lineHeight(_ value: BatchValue?, size: CGFloat) -> CGFloat? {
        if let ratio = value?.number { return lineHeight(ratio: ratio, size: size) }
        if let px = value?.string, px.hasSuffix("px"), let n = Float(px.dropLast(2)) { return CGFloat(n) }
        return nil
    }

    package static func run(_ text: String, style: NodeStyle, defaultSize: Double = Double(SessionFacts.defaultRootFontSize)) -> Run {
        let size = CGFloat(Float(style["font_size"]?.number ?? defaultSize))
        return Run(text: text, size: size, weight: Int(style["font_weight"]?.number ?? 400),
                   family: Int(style["font_family"]?.number ?? 0), italic: style["font_style"]?.string == "italic",
                   lineHeight: lineHeight(style["line_height"], size: size), letterSpacing: CGFloat(Float(style["letter_spacing"]?.number ?? 0)),
                   numeric: Int(style["font_variant_numeric"]?.number ?? 0),
                   ligatures: Int(style["font_variant_ligatures"]?.number ?? 0),
                   stretch: CGFloat(Float(style["font_stretch"]?.number ?? 100)),
                   variations: FontAxis.of(style), features: FontFeature.of(style))
    }
    package static func spec(runs input: [Run], style: NodeStyle, props: [String: String], strut: Run,
                             color: [Double] = [0, 0, 0, 255], language: String = "", flow: Bool = false,
                             resolveRuns: ([Run]) -> [Run] = { $0 }) -> Spec {
        var runs = input
        let align = alignment(style), rtl = style["direction"]?.string == "rtl"
        func number(_ name: String) -> Double { style[name]?.number ?? 0 }
        // A fitted paragraph is drawn at the scale the kernel's layout chose
        // for it, as it was measured (`-exact-fit`, LLP 1116.001 D1.4).
        let fit = props["fitScale"].flatMap(Float.init) ?? 1
        if fit != 1 { runs = runs.map { $0.scaled(fit) } }
        runs = resolveRuns(runs)
        let whiteSpace: Int
        switch style["white_space"]?.string {
        case "pre-wrap": whiteSpace = 1
        case "nowrap": whiteSpace = 2
        case "pre-line": whiteSpace = 3
        case "pre": whiteSpace = 4
        default: whiteSpace = 0
        }
        // CSS collapses white space before shaping, as the measurer does in
        // Rust with the same function (LLP 1053 G5); Markdown keeps its lines.
        let source = whiteSpace == 1 || whiteSpace == 4 || props["markup"] == "markdown" ? SourceMap() : SourceMap.collapse(&runs, whiteSpace: whiteSpace)
        let lineClamp = Int(number("line_clamp"))
        // `text-overflow: ellipsis` applies to a box that clips its inline overflow.
        let clips = (style["overflow_x"]?.string).map { $0 != "visible" } ?? false
        var spec = Spec(runs: runs, align: align, lineClamp: lineClamp,
                        color: color,
                        overflowWrap: style["overflow_wrap"]?.string == "anywhere" ? 2 : style["overflow_wrap"]?.string == "break-word" ? 1 : 0, direction: rtl ? 1 : 0, whiteSpace: whiteSpace, strut: strut.scaled(fit))
        spec.ellipsis = lineClamp == 0 && clips && style["text_overflow"]?.string == "ellipsis"
        let hasAtoms = props["atoms"].map { !$0.isEmpty && $0 != "[]" } ?? false
        spec.natural = isNatural(style) && props["markup"] != "markdown" && !hasAtoms // its source is not what it shows, as the kernel measures it
        spec.source = source
        spec.textIndent = CGFloat(Float(number("text_indent")))
        switch style["hyphens"]?.string {
        case "none": spec.hyphens = 1
        case "auto": spec.hyphens = 2
        default: spec.hyphens = 0
        }
        switch style["text_box_trim"]?.string {
        case "trim-start": spec.textBoxTrim = 1
        case "trim-end": spec.textBoxTrim = 2
        case "trim-both": spec.textBoxTrim = 3
        default: spec.textBoxTrim = 0
        }
        let edge = style["text_box_edge"]?.string ?? "auto"
        spec.textBoxOver = edge.hasPrefix("cap") ? 1 : edge.hasPrefix("ex") ? 2 : 0
        spec.textBoxUnder = edge.hasSuffix("alphabetic") ? 1 : 0
        spec.balance = style["text_wrap_style"]?.string == "balance"
        spec.antialiased = style["font_smoothing"]?.string == "antialiased"
        // The kernel's measurer hyphenates by the same document language.
        if spec.automaticHyphens { spec.language = language }
        // The flow walker has no emergency-hyphen priority; keep manual opportunities there.
        spec.hyphenateAuto(allowEmergency: !flow)
        return spec
    }
}
