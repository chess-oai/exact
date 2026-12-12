// Badges and tvOS dots are drawn as images so UIKit owns the bar item's focus.
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

#if os(tvOS)
struct BarDotFace: Equatable {
    /// A dot is a bar icon. Bound each bitmap dimension even for oversized authored boxes.
    private static let pixelLimit: CGFloat = 256

    let rect: CGRect
    let size: CGSize
    let color: [Double]
    let corners: [CGSize]
    let opacity: CGFloat
    let tintShare: Double?

    init?(_ button: NodeView) {
        guard button.kind == "button", let presenter = button.presenter else { return nil }
        func children(of id: UInt32) -> [UInt32] {
            presenter.flats.children(of: id) ?? presenter.views[id]?.childNodes.map(\.id) ?? []
        }
        var dot: (style: NodeStyle, host: NodeView, left: CGFloat, right: CGFloat, opacity: CGFloat)?
        func walk(_ id: UInt32, host: NodeView, left: CGFloat, right: CGFloat, opacity: CGFloat) -> Bool {
            let leaf = presenter.flats.leaves[id], node = presenter.views[id]
            guard let style = leaf?.style ?? node?.style, style["display"]?.string != "none" else { return true }
            let kids = children(of: id), shown = !cssVisibilityHides(style)
            let owner = node ?? host
            let alpha = opacity * (leaf.map { CGFloat($0.opacity) } ?? node?.alpha ?? 1)
            guard alpha > 0 else { return true } // nothing in it paints
            if kids.isEmpty {
                guard shown else { return true }
                guard dot == nil, leaf != nil || node?.kind == "view" else { return false }
                dot = (style, owner, left, right, alpha)
                return true
            }
            // The dot may be inside boxes that hold only it (a `row` around it). One that paints a fill is no
            // such box: an image of the dot alone would drop the fill. A hidden box paints none, and a
            // descendant of it that computes `visible` still paints (CSS 2.2 §11.2).
            guard !shown || leaf != nil || node?.kind == "view" else { return false }
            let fills = style["background_image"] != nil || style["background_color"].map { fill in
                (fill.channels(dark: owner.drawsDark, contrast: owner.drawsHighContrast, elevated: owner.drawsElevated, tint: fill.namesTint ? owner.carriedTint : nil)?[3] ?? 1) > 0
            } == true
            if shown && fills { return false }
            let innerLeft = left + max(0, CGFloat(style["padding_left"]?.number ?? 0))
            let innerRight = right + max(0, CGFloat(style["padding_right"]?.number ?? 0))
            return kids.allSatisfy { walk($0, host: owner, left: innerLeft, right: innerRight, opacity: alpha) }
        }
        let buttonLeft = max(0, button.number("padding_left")), buttonRight = max(0, button.number("padding_right"))
        guard children(of: button.id).allSatisfy({ walk($0, host: button, left: buttonLeft, right: buttonRight, opacity: 1) }),
              let (style, host, left, right, opacity) = dot,
              let width = style["width"]?.number, let height = style["height"]?.number, width > 0, height > 0,
              let fill = style["background_color"] else { return nil }
        let totalWidth = left + width + right
        guard totalWidth.isFinite, height.isFinite else { return nil }
        rect = CGRect(x: left, y: 0, width: width, height: height)
        size = CGSize(width: totalWidth, height: height)
        let tint = fill.namesTint ? host.carriedTint : nil
        guard let color = fill.channels(dark: host.drawsDark, contrast: host.drawsHighContrast, elevated: host.drawsElevated, tint: tint) else { return nil }
        self.color = color
        corners = BorderPaint.reduced(BorderPaint.radii(style, in: rect), in: rect)
        self.opacity = opacity
        tintShare = fill.tintAlpha
    }

    var source: String { "\(rect):\(size):\(color):\(corners):\(opacity):\(tintShare ?? -1)" }

    func image(dimmed: Bool) -> UIImage {
        let ink = TextEngine.color(color)
        let format = UIGraphicsImageRendererFormat.default()
        let side = Self.pixelLimit / format.scale
        let scale = min(1, side / max(size.width, size.height))
        let pixel = 1 / format.scale
        let output = CGSize(width: max(pixel, min(side, size.width * scale)),
                            height: max(pixel, min(side, size.height * scale)))
        return UIGraphicsImageRenderer(size: output, format: format).image { context in
            context.cgContext.scaleBy(x: scale, y: scale)
            context.cgContext.setAlpha(opacity)
            let fill = dimmed ? tintShare.map { ink.dimmedTint(share: $0) } ?? ink : ink
            fill.setFill()
            UIBezierPath(cgPath: BorderPaint.roundedRect(rect, corners, shape: nil)).fill()
        }.withRenderingMode(.alwaysOriginal)
    }
}
#endif

/// A bar button's badge (dot or string, #2489, #3417): uses `UIBarButtonItem.Badge`
/// on iOS 26+ and `composite(onto:)` before iOS 26 (and on tvOS) when size and
/// full-round shape are unsaid, and paints at the displayed item's public frame on
/// iOS when size or non-round corners are authored.
struct BarItemBadge: Equatable {
    private static let legacyBadgeFont = UIFont.systemFont(ofSize: 10, weight: .semibold)
    /// UIKit's iOS 26+ `UIBarButtonItem.Badge` draws fixed-size 12 pt semibold
    /// numerals (measured on iOS 27.2: `"88"` ink 14.33 × 8.67 pt, `"100"` 20.0 × 8.67 pt,
    /// invariant across Dynamic Type and Bold Text).
    private static let nativeBadgeFont = UIFont.systemFont(ofSize: 12, weight: .semibold)
    /// UIKit's iOS 26+ indicator center sits 2.5 pt inside the upper-trailing corner of
    /// a standalone bar item (measured on iOS 26.5/27.2), and 6.5 pt inside an item sharing
    /// a glass background capsule (+4 pt inward). Growing pills overhang up to ~7.33 pt past
    /// the trailing edge and ~6.67 pt above top.
    private static let anchorInset: CGFloat = 2.5
    private static let sharedAnchorInsetX: CGFloat = 6.5
    static let trailingOverhang: CGFloat = 7.33
    static let topOverhang: CGFloat = 6.67
    /// On iOS 27+, UIKit wraps long count strings (such as `"999999"`) onto multiple lines
    /// inside a ~47 pt pill (~40.5 pt text width, ~34.3 pt tall for two lines).
    private static let wrappedCountMaxTextWidth: CGFloat = 40.5
    private static let wrappedLineAdvance: CGFloat = 16.0
    static var wrapsNativeBarBadge: Bool {
        #if os(iOS)
        if #available(iOS 27.0, *) { return true }
        #endif
        return false
    }

    let text: String?
    let accessibilityText: String?
    let bgLight: [Double], bgDark: [Double]
    let bgFollowsTint: Bool, bgTintShare: Double?
    let fgLight: [Double]?, fgDark: [Double]?, fgFollowsTint: Bool
    let boxStyle: NodeStyle

    private static func badgeFont(usesSystemBadge: Bool) -> UIFont {
        usesSystemBadge ? nativeBadgeFont : legacyBadgeFont
    }

    private init?(text: String?, spoken: String?, bg: BatchValue?, fg: BatchValue?, style: NodeStyle, on node: NodeView) {
        guard let bg,
              let light = Self.channels(bg, on: node, dark: false),
              let dark = Self.channels(bg, on: node, dark: true),
              light[3] > 0 || dark[3] > 0 else { return nil }
        (self.text, accessibilityText, bgLight, bgDark, boxStyle) = (text, spoken, light, dark, style)
        (bgFollowsTint, bgTintShare) = (bg.tintAlpha == 1, bg.tintAlpha)
        if let fg,
           let fl = Self.channels(fg, on: node, dark: false),
           let fd = Self.channels(fg, on: node, dark: true) {
            (fgLight, fgDark, fgFollowsTint) = (fl, fd, fg.tintAlpha == 1)
        } else {
            (fgLight, fgDark, fgFollowsTint) = (nil, nil, false)
        }
    }

    init?(native badge: ButtonFace.ItemBadge, on button: NodeView) {
        self.init(text: badge.text, spoken: badge.accessibilityText,
                  bg: badge.background, fg: badge.foreground, style: badge.style, on: button)
    }

    init?(custom box: NodeView, on button: NodeView) {
        guard !box.isParagraph, box.kind != "image",
              !box.isHidden, box.style["display"]?.string != "none", box.alpha > 0,
              !(button.presenter?.flats.children(of: box.id) ?? []).contains(where: { button.presenter?.flats.leaves[$0] != nil }) else { return nil }
        let kids = box.childNodes, label: String?, fg: BatchValue?
        if kids.isEmpty {
            (label, fg) = (nil, nil)
        } else if kids.count == 1, let child = kids.first, child.isParagraph,
                  !child.isHidden, child.style["display"]?.string != "none", child.alpha > 0 {
            let trimmed = child.drawnContent.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { return nil }
            label = trimmed
            fg = child.wrote("text_color") ? child.style["text_color"] : (box.wrote("text_color") ? box.style["text_color"] : nil)
        } else {
            return nil
        }
        let spoken: String?
        if box.props["accessibilityElementsHidden"] == "true" {
            spoken = nil
        } else {
            let raw = (box.authoredLabel ?? box.exposedContent(naming: true)).trimmingCharacters(in: .whitespacesAndNewlines)
            spoken = raw.isEmpty ? nil : raw
        }
        self.init(text: label, spoken: spoken, bg: box.style["background_color"], fg: fg, style: box.style, on: box)
    }

    init?(leaf: FlatLeaf, on button: NodeView) {
        guard leaf.style["display"]?.string != "none", !cssVisibilityHides(leaf.style), leaf.opacity > 0,
              (button.presenter?.flats.children(of: leaf.id) ?? []).isEmpty else { return nil }
        self.init(text: nil, spoken: nil, bg: leaf.style["background_color"], fg: nil, style: leaf.style, on: button)
    }

    private static func channels(_ value: BatchValue, on node: NodeView, dark: Bool) -> [Double]? {
        value.channels(dark: dark, contrast: node.drawsHighContrast, elevated: node.drawsElevated,
                       tint: value.namesTint ? node.carriedTint : nil)
    }

    /// Shared text measurement for `usesAuthoredGeometry` and `paint`: wraps long native
    /// badge counts inside `maxWidth` when UIKit's multi-line pill layout applies.
    private static func measureText(_ text: String, font: UIFont, maxWidth: CGFloat?) -> (size: CGSize, lines: Int, style: NSParagraphStyle?) {
        let single = (text as NSString).size(withAttributes: [.font: font])
        guard let maxWidth, maxWidth > 0, single.width > maxWidth + 0.01 else {
            return (single, 1, nil)
        }
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        style.lineBreakMode = .byCharWrapping
        let rect = (text as NSString).boundingRect(
            with: CGSize(width: maxWidth, height: .greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading],
            attributes: [.font: font, .paragraphStyle: style],
            context: nil
        )
        let lines = max(1, Int((rect.height / max(font.lineHeight, 1)).rounded()))
        return (CGSize(width: min(maxWidth, rect.width), height: rect.height), lines, style)
    }

    /// Default size when width or height is unsaid: UIKit's `UIBarButtonItem.Badge`
    /// on iOS 26+ (measured ~17.67–18 pt dot, 18.33 pt single-line pill height with ~7.5 pt
    /// horizontal padding, expanding by ~16 pt per wrapped line on iOS 27+) and
    /// `composite(onto:)` before iOS 26 (8 pt dot / 14 pt pill).
    private func defaultSize(usesSystemBadge: Bool, measured: CGSize?, lines: Int = 1) -> CGSize {
        if usesSystemBadge {
            return measured.map {
                let height: CGFloat = lines > 1 ? 18.33 + CGFloat(lines - 1) * Self.wrappedLineAdvance : 18.33
                return CGSize(width: max(18.33, ($0.width + 7.5).rounded()), height: height)
            } ?? CGSize(width: 18, height: 18)
        }
        return measured.map { CGSize(width: max(14, ceil($0.width) + 6), height: 14) }
            ?? CGSize(width: 8, height: 8)
    }

    /// LLP 1115 (author > platform > CSS default): UIKit's `UIBarButtonItem.Badge`
    /// exposes only colours and font, so unsaid geometry and full-round corners stay
    /// on the platform badge while an authored size or non-round radius paints as written.
    func usesAuthoredGeometry(usesSystemBadge: Bool, wrapsLongCount: Bool = Self.wrapsNativeBarBadge) -> Bool {
        let sized = ["width", "height", "min_width", "max_width", "min_height", "max_height"]
            .contains { key in
                guard let value = boxStyle[key] else { return false }
                return value.string != "auto"
            }
        if sized || boxStyle["aspect_ratio"] != nil { return true }
        guard BorderPaint.hasRadius(boxStyle) else { return false }
        let font = Self.badgeFont(usesSystemBadge: usesSystemBadge)
        let wrapWidth: CGFloat? = usesSystemBadge && wrapsLongCount ? Self.wrappedCountMaxTextWidth : nil
        let layout = text.map { Self.measureText($0, font: font, maxWidth: wrapWidth) }
        let rect = CGRect(origin: .zero, size: defaultSize(usesSystemBadge: usesSystemBadge, measured: layout?.size, lines: layout?.lines ?? 1))
        let half = min(rect.width, rect.height) / 2
        return BorderPaint.reduced(BorderPaint.radii(boxStyle, in: rect), in: rect)
            .contains { abs($0.width - half) > 0.01 || abs($0.height - half) > 0.01 }
    }

    var source: String {
        "\(text ?? "<dot>")|\(accessibilityText ?? "")|\(bgLight)|\(bgDark)|\(bgFollowsTint)|\(bgTintShare ?? 0)|\(fgLight ?? [])|\(fgDark ?? [])|\(fgFollowsTint)|\(BatchValue.object(boxStyle).key)"
    }

    #if os(iOS)
    @MainActor
    @available(iOS 26.0, *)
    func nativeBadge(accent: UIColor?) -> UIBarButtonItem.Badge {
        var badge: UIBarButtonItem.Badge = text.map { .string($0) } ?? .indicator()
        badge.backgroundColor = bgFollowsTint
            ? (accent ?? SystemColor.tint(1))
            : UIColor { TextEngine.color($0.userInterfaceStyle == .dark ? bgDark : bgLight) }
        if fgFollowsTint {
            badge.foregroundColor = accent ?? SystemColor.tint(1)
        } else if let fl = fgLight, let fd = fgDark {
            badge.foregroundColor = UIColor { TextEngine.color($0.userInterfaceStyle == .dark ? fd : fl) }
        }
        return badge
    }

    /// Paint the badge for `itemFrame` (the displayed unbadged item), resolving
    /// percentages against `itemFrame.size`, intrinsic keywords against the badge
    /// content, and bounding the raster to `visibleBounds` (returning `nil` when empty).
    /// `tint` is already resolved for the platform badge's dimming rules (undimmed when
    /// authored by an accent; the bar's `tintColor` when inherited on iOS 26+; `nil`
    /// falls back to the badge's `carriedTint`-resolved `bgLight`/`bgDark` and `fgLight`/`fgDark`).
    func paint(for itemFrame: CGRect, visibleBounds: CGRect, tint: UIColor?, dimmed: Bool,
               dark: Bool, rtl: Bool, scale: CGFloat,
               usesSystemBadge: Bool = HeaderShape.Item.usesNativeBarBadge,
               sharedBackground: Bool = false,
               glyphSize: CGSize? = nil,
               wrapsLongCount: Bool = Self.wrapsNativeBarBadge) -> (image: UIImage, frame: CGRect)? {
        guard !visibleBounds.isNull, !visibleBounds.isEmpty else { return nil }
        let fillRaw = TextEngine.color(dark ? bgDark : bgLight)
        let fill = bgFollowsTint ? (tint ?? fillRaw)
            : (!usesSystemBadge && dimmed ? bgTintShare.map { fillRaw.dimmedTint(share: $0) } ?? fillRaw : fillRaw)
        let font = Self.badgeFont(usesSystemBadge: usesSystemBadge)
        var attrs: [NSAttributedString.Key: Any]? = text.map { _ in
            let fgRaw = fgLight.flatMap { l in fgDark.map { TextEngine.color(dark ? $0 : l) } }
            let fg = fgFollowsTint ? (tint ?? fgRaw ?? .white) : (fgRaw ?? .white)
            return [.font: font, .foregroundColor: fg]
        }
        let wrapWidth: CGFloat? = usesSystemBadge && wrapsLongCount ? Self.wrappedCountMaxTextWidth : nil
        let textLayout = text.map { Self.measureText($0, font: font, maxWidth: wrapWidth) }
        let measured = textLayout?.size
        let singleMeasured = text.map { ($0 as NSString).size(withAttributes: [.font: font]) }
        let maxContentW = singleMeasured.map { ceil($0.width) } ?? 0
        let contentH = singleMeasured.map { ceil($0.height) } ?? 0
        let minContentW: CGFloat = text.map { t in
            t.components(separatedBy: .whitespacesAndNewlines)
                .filter { !$0.isEmpty }
                .map { ceil(($0 as NSString).size(withAttributes: [.font: font]).width) }
                .max() ?? maxContentW
        } ?? 0
        let basis = itemFrame.size
        func paddingLength(_ key: String) -> CGFloat {
            guard let n = boxStyle[key]?.length(basis: basis.width), n.isFinite else { return 0 }
            return max(0, n)
        }
        let pad = ["top", "right", "bottom", "left"].map { paddingLength("padding_" + $0) }
        let borderBox = boxStyle["box_sizing"]?.string == "border-box"
        let iw = pad[1] + pad[3], ih = pad[0] + pad[2]
        let ideal = defaultSize(usesSystemBadge: usesSystemBadge, measured: measured, lines: textLayout?.lines ?? 1)
        // Resolve every sizing declaration to border-box points; CSS intrinsic keywords
        // (`min-content`, `max-content`, `fit-content`) give the border box regardless of `box-sizing`.
        func borderSize(_ key: String, axis: String, inset: CGFloat) -> CGFloat? {
            guard let value = boxStyle[key] else { return nil }
            let available = axis == "width" ? basis.width : basis.height
            if let keyword = value.string {
                switch keyword {
                case "min-content":
                    return (axis == "width" ? minContentW : contentH) + inset
                case "max-content":
                    return (axis == "width" ? maxContentW : contentH) + inset
                case "fit-content":
                    let inner = axis == "width"
                        ? min(maxContentW, max(minContentW, max(0, available - inset)))
                        : contentH
                    return inner + inset
                default:
                    return nil
                }
            }
            guard let n = value.length(basis: available), n.isFinite else { return nil }
            let clamped = max(0, n)
            return borderBox ? max(clamped, inset) : clamped + inset
        }
        func clamp(_ value: CGFloat, _ lower: CGFloat, _ upper: CGFloat) -> CGFloat {
            max(lower, min(value, upper))
        }
        let minW = max(iw, borderSize("min_width", axis: "width", inset: iw) ?? 0)
        let maxW = borderSize("max_width", axis: "width", inset: iw) ?? .infinity
        let minH = max(ih, borderSize("min_height", axis: "height", inset: ih) ?? 0)
        let maxH = borderSize("max_height", axis: "height", inset: ih) ?? .infinity
        let width = borderSize("width", axis: "width", inset: iw)
        let height = borderSize("height", axis: "height", inset: ih)
        let ratio = boxStyle["aspect_ratio"]?.array
        let contentRatio = !borderBox || ratio?.last?.number == 1
        let rx = contentRatio ? iw : 0, ry = contentRatio ? ih : 0
        var bw = clamp(width ?? ideal.width + iw, minW, maxW)
        var bh = clamp(height ?? ideal.height + ih, minH, maxH)
        if let r = ratio?.first?.number, r > 0 {
            if width == nil, height != nil {
                bw = clamp(max(0, bh - ry) * r + rx, minW, maxW)
            } else if height == nil {
                if width == nil {
                    // CSS Sizing Level 4 §5.2: transfer opposite-axis min/max constraints through
                    // `aspect-ratio` before finalizing either automatic dimension.
                    let tMinW = max(0, minH - ry) * r + rx
                    let tMaxW = maxH.isFinite ? max(0, maxH - ry) * r + rx : .infinity
                    bw = clamp(clamp(ideal.width + iw, tMinW, tMaxW), minW, maxW)
                }
                bh = clamp(max(0, bw - rx) / r + ry, minH, maxH)
            }
        }
        guard bw > 0, bh > 0 else { return nil }
        let x: CGFloat, y: CGFloat
        if !usesSystemBadge, let glyphSize {
            // Compatibility design (`usesNativeBadge == false`): anchor symbol badges to the
            // centered glyph's upper-trailing corner, matching `composite(onto:)`.
            let iconW = max(glyphSize.width, 22), iconH = max(glyphSize.height, 22)
            let iconRect = CGRect(x: itemFrame.midX - iconW / 2, y: itemFrame.midY - iconH / 2, width: iconW, height: iconH)
            if text != nil {
                x = rtl ? iconRect.minX - 2 : iconRect.maxX - bw + 2
                y = iconRect.minY - 2
            } else {
                x = rtl ? iconRect.minX : iconRect.maxX - bw
                y = iconRect.minY
            }
        } else {
            let baseInsetX = min(Self.anchorInset, basis.width / 2)
            let insetX = min(usesSystemBadge && sharedBackground ? Self.sharedAnchorInsetX : Self.anchorInset, basis.width / 2)
            let insetY = min(Self.anchorInset, basis.height / 2)
            let overhangX = Self.trailingOverhang - (insetX - baseInsetX)
            let anchorX = rtl ? itemFrame.minX + insetX : itemFrame.maxX - insetX
            let anchorY = itemFrame.minY + insetY
            x = rtl
                ? max(anchorX - bw / 2, itemFrame.minX - overhangX)
                : min(anchorX - bw / 2, itemFrame.maxX + overhangX - bw)
            y = max(anchorY - bh / 2, itemFrame.minY - Self.topOverhang)
        }
        let badgeFrame = CGRect(x: x, y: y, width: bw, height: bh)
        let drawRect = badgeFrame.intersection(visibleBounds)
        guard !drawRect.isNull, !drawRect.isEmpty, drawRect.width.isFinite, drawRect.height.isFinite else { return nil }
        let box = CGRect(x: badgeFrame.minX - drawRect.minX, y: badgeFrame.minY - drawRect.minY, width: bw, height: bh)
        let rawRadii = BorderPaint.hasRadius(boxStyle) ? BorderPaint.radii(boxStyle, in: box)
            : Array(repeating: CGSize(width: min(bw, bh) / 2, height: min(bw, bh) / 2), count: 4)
        let outline = BorderPaint.roundedRect(box, BorderPaint.reduced(rawRadii, in: box), shape: nil)
        let format = UIGraphicsImageRendererFormat.default()
        format.scale = min(3, max(1, scale))
        let drawLayout: (size: CGSize, lines: Int, style: NSParagraphStyle?)? = text.map { t in
            let availW: CGFloat? = width != nil ? max(1, bw - iw) : wrapWidth
            return Self.measureText(t, font: font, maxWidth: availW)
        }
        if let style = drawLayout?.style { attrs?[.paragraphStyle] = style }
        let image = UIGraphicsImageRenderer(size: drawRect.size, format: format).image { ctx in
            ctx.cgContext.addPath(outline)
            ctx.cgContext.setFillColor(fill.cgColor)
            ctx.cgContext.fillPath()
            if let text, let attrs, let drawLayout {
                if drawLayout.lines > 1 {
                    let textW = min(max(1, bw - iw), ceil(drawLayout.size.width))
                    let textH = ceil(drawLayout.size.height)
                    let textRect = CGRect(
                        x: box.midX + (pad[3] - pad[1] - textW) / 2,
                        y: box.midY + (pad[0] - pad[2] - textH) / 2,
                        width: textW, height: textH
                    )
                    (text as NSString).draw(with: textRect, options: [.usesLineFragmentOrigin, .usesFontLeading], attributes: attrs, context: nil)
                } else {
                    (text as NSString).draw(at: CGPoint(x: box.midX + (pad[3] - pad[1] - drawLayout.size.width) / 2,
                                                       y: box.midY + (pad[0] - pad[2] - drawLayout.size.height) / 2), withAttributes: attrs)
                }
            }
        }
        return (image, drawRect)
    }
    #endif

    /// Fallback for iOS < 26 unsaid badges and tvOS: draw the 8 pt dot or 14 pt pill
    /// flush to the upper-trailing corner of the icon image.
    func composite(onto base: UIImage, tint: UIColor, dimmed: Bool, dark: Bool) -> UIImage {
        let fillRaw = TextEngine.color(dark ? bgDark : bgLight)
        let fill = bgFollowsTint ? tint : (dimmed ? bgTintShare.map { fillRaw.dimmedTint(share: $0) } ?? fillRaw : fillRaw)
        let size = CGSize(width: max(base.size.width, 22), height: max(base.size.height, 22))
        let format = UIGraphicsImageRendererFormat.default()
        return UIGraphicsImageRenderer(size: size, format: format).image { _ in
            let glyph = base.withTintColor(tint, renderingMode: .alwaysOriginal)
            let origin = CGPoint(x: (size.width - base.size.width) / 2, y: (size.height - base.size.height) / 2)
            glyph.draw(in: CGRect(origin: origin, size: base.size))
            if let text {
                let fg = fgFollowsTint ? tint : fgLight.flatMap { l in fgDark.map { TextEngine.color(dark ? $0 : l) } } ?? .white
                let attrs: [NSAttributedString.Key: Any] = [.font: Self.legacyBadgeFont, .foregroundColor: fg]
                let measured = (text as NSString).size(withAttributes: attrs)
                let h: CGFloat = 14
                let w = max(h, ceil(measured.width) + 6)
                let rect = CGRect(x: size.width - w + 2, y: -2, width: w, height: h)
                fill.setFill()
                UIBezierPath(roundedRect: rect, cornerRadius: h / 2).fill()
                (text as NSString).draw(at: CGPoint(x: rect.midX - measured.width / 2, y: rect.midY - measured.height / 2), withAttributes: attrs)
            } else {
                let d: CGFloat = 8
                let rect = CGRect(x: size.width - d, y: 0, width: d, height: d)
                fill.setFill()
                UIBezierPath(ovalIn: rect).fill()
            }
        }.withRenderingMode(.alwaysOriginal)
    }
}

#if os(iOS)
final class BadgeBarItem: UIBarButtonItem {
    var paintBadge: ((UIView, UIColor?, UIColor?, CGRect, CGRect, Bool) -> (image: UIImage, frame: CGRect)?)? { didSet { painted = nil } }
    private struct PaintKey: Equatable {
        let frame: CGRect
        let clip: CGRect
        let overlay: UInt64
        let generation: UInt64
        let sharedBackground: Bool
        let dimmed: Bool
        let style: UIUserInterfaceStyle
        let tint: UIColor?
        let restingTint: UIColor?
    }
    private var painted: PaintKey?
    lazy var badgeView = UIImageView()

    func placeBadge(in overlay: BarBadgeOverlay, frame: CGRect, clip: CGRect, traitsFrom view: UIView,
                    tint: UIColor? = nil, sharedBackground: Bool = false) {
        let traits = view.traitCollection
        let barTint = tint ?? view.tintColor
        let key = PaintKey(
            frame: frame, clip: clip, overlay: overlay.overlayID, generation: overlay.repaintGeneration,
            sharedBackground: sharedBackground, dimmed: view.tintAdjustmentMode == .dimmed,
            style: traits.userInterfaceStyle,
            tint: barTint?.resolvedColor(with: traits),
            restingTint: overlay.restingTint?.resolvedColor(with: traits)
        )
        if painted != key {
            if let result = paintBadge?(view, barTint, overlay.restingTint, frame, clip, sharedBackground) {
                badgeView.image = result.image
                badgeView.frame = result.frame
            } else {
                badgeView.image = nil
            }
            painted = key
        }
        guard badgeView.image != nil else { badgeView.removeFromSuperview(); return }
        if badgeView.superview !== overlay { overlay.addSubview(badgeView) }
    }
}

/// Paints authored-geometry bar badges at each item's public `frame(in:)` so
/// UIKit continues to draw the untouched SF Symbol and Liquid Glass capsule.
final class BarBadgeOverlay: UIView {
    private static let maxFrameRetries = 12
    private static var nextOverlayID: UInt64 = 0
    let overlayID: UInt64
    weak var toolbar: UINavigationController?
    weak var host: NavigationHost?
    private(set) var repaintGeneration: UInt64 = 0
    /// The bar's tint as UIKit last gave it undimmed, which a dimmed view cannot read
    /// (same pattern as `Viewport.restingTint`).
    private(set) var restingTint: UIColor?
    private var frameRetries = 0
    private var retryScheduled = false
    /// Non-interactive observer mounted inside `toolbar.toolbar` so sibling bottom-toolbar
    /// overlays repaint immediately when the displayed toolbar's tint or dimming changes.
    private static let defaultDetachedTint: UIColor? = UIView().tintColor
    private var toolbarTintView: BarFaceTintView?

    static func invalidate(in bar: UIView, prepare: Bool = false) {
        if let overlay = bar.subviews.first(where: { $0 is BarBadgeOverlay }) as? BarBadgeOverlay {
            if overlay.frame != bar.bounds { overlay.frame = bar.bounds }
            bar.bringSubviewToFront(overlay)
            overlay.frameRetries = 0
            overlay.setNeedsLayout()
        } else if prepare {
            BarBadgeOverlay().mount(in: bar)
        }
    }

    override init(frame: CGRect) {
        Self.nextOverlayID &+= 1
        overlayID = Self.nextOverlayID
        super.init(frame: frame)
        autoresizingMask = [.flexibleWidth, .flexibleHeight]
        isUserInteractionEnabled = false
        accessibilityElementsHidden = true
        layer.zPosition = 1
        registerForTraitChanges(UITraitCollection.systemTraitsAffectingColorAppearance + [
            UITraitLayoutDirection.self, UITraitLegibilityWeight.self, UITraitDisplayScale.self,
        ]) { (view: BarBadgeOverlay, _: UITraitCollection) in view.repaint() }
    }
    required init?(coder: NSCoder) { nil }

    func mount(in view: UIView) {
        if superview !== view {
            frame = view.bounds
            view.addSubview(self)
        } else {
            if frame != view.bounds { frame = view.bounds }
            view.bringSubviewToFront(self)
        }
        frameRetries = 0
        setNeedsLayout()
    }

    override func didMoveToSuperview() {
        super.didMoveToSuperview()
        if superview == nil {
            toolbarTintView?.removeFromSuperview()
            toolbarTintView = nil
        }
    }

    private func observeToolbarTint(_ bar: UIView?) {
        guard let bar else {
            toolbarTintView?.removeFromSuperview()
            toolbarTintView = nil
            return
        }
        let observer = toolbarTintView ?? BarFaceTintView(frame: .zero)
        observer.isUserInteractionEnabled = false
        observer.accessibilityElementsHidden = true
        observer.changed = { [weak self] in self?.repaint() }
        if observer.superview !== bar { bar.addSubview(observer) }
        toolbarTintView = observer
    }

    private static func hasSharedBackground(_ item: UIBarButtonItem, in group: [UIBarButtonItem], isToolbar: Bool) -> Bool {
        guard #available(iOS 26.0, *) else { return false }
        guard !item.hidesSharedBackground, item.sharesBackground else { return false }
        if isToolbar { return true }
        let visible = group.filter { !$0.isHidden }
        guard let index = visible.firstIndex(where: { $0 === item }) else { return false }
        let sharesPeer: (UIBarButtonItem) -> Bool = { peer in
            !peer.hidesSharedBackground && peer.sharesBackground
                && (peer.image != nil || peer.title != nil || peer.customView != nil)
        }
        if index > 0, sharesPeer(visible[index - 1]) { return true }
        if index + 1 < visible.count, sharesPeer(visible[index + 1]) { return true }
        return false
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil {
            if toolbar == nil, tintAdjustmentMode != .dimmed, superview?.tintAdjustmentMode != .dimmed {
                restingTint = tintColor
            }
            repaint()
        }
    }
    override func tintColorDidChange() {
        super.tintColorDidChange()
        if toolbar == nil, tintAdjustmentMode != .dimmed, superview?.tintAdjustmentMode != .dimmed {
            restingTint = tintColor
        }
        repaint()
    }

    private var trackedItems: [UIBarButtonItem] {
        let top = (superview as? UINavigationBar)?.topItem
        return toolbar.flatMap { host?.barTop($0)?.toolbarItems } ?? (top?.leftBarButtonItems ?? []) + (top?.rightBarButtonItems ?? [])
    }

    func repaint() {
        frameRetries = 0
        repaintGeneration &+= 1
        setNeedsLayout()
    }

    private func scheduleFrameRetry() {
        guard window != nil, !retryScheduled, frameRetries < Self.maxFrameRetries else { return }
        retryScheduled = true
        let attempt = frameRetries
        frameRetries += 1
        let work = { [weak self] in
            guard let self else { return }
            self.retryScheduled = false
            self.superview?.bringSubviewToFront(self)
            self.setNeedsLayout()
        }
        if attempt == 0 {
            DispatchQueue.main.async(execute: work)
        } else {
            DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(16), execute: work)
        }
    }

    private func visibleClip(for band: CGRect) -> CGRect {
        guard let window else { return .null }
        return band.intersection(convert(window.bounds, from: window))
    }

    private func isToolbarSelected(_ toolbar: UINavigationController) -> Bool {
        guard let selected = toolbar.tabBarController?.selectedViewController else { return true }
        return sequence(first: toolbar as UIViewController, next: \.parent).contains { $0 === selected }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        var placed = Set<ObjectIdentifier>()
        var awaitingFrame = false
        if let toolbar {
            // Read displayed item geometry without window hit-testing so a transparent view
            // intercepting touches over the bar does not hide a visible badge.
            guard let window, !toolbar.isToolbarHidden,
                  toolbar.viewIfLoaded?.window === window, !toolbar.view.isHidden,
                  isToolbarSelected(toolbar),
                  host?.barTop(toolbar)?.viewIfLoaded?.window === window else {
                observeToolbarTint(nil)
                for view in subviews { view.removeFromSuperview() }
                frameRetries = 0
                return
            }
            let items = trackedItems
            let shownFrames: [CGRect] = items.compactMap { item in
                guard !item.isHidden, let frame = item.frame(in: self), !frame.isEmpty else { return nil }
                return frame
            }
            guard let itemsBand = shownFrames.reduce(nil as CGRect?, { acc, r in acc?.union(r) ?? r }) else {
                for view in subviews { view.removeFromSuperview() }
                if items.contains(where: { !$0.isHidden && ($0 as? BadgeBarItem)?.paintBadge != nil }) {
                    scheduleFrameRetry()
                } else {
                    frameRetries = 0
                }
                return
            }
            let shownToolbar = RouteGeometry.shownBar(toolbar.toolbar)
            observeToolbarTint(shownToolbar ?? toolbar.toolbar)
            let shownTabBar = RouteGeometry.shownBar(toolbar.tabBarController?.tabBar)
            let barBand: CGRect
            if let shownToolbar {
                barBand = convert(shownToolbar.bounds, from: shownToolbar).union(itemsBand)
            } else if let shownTabBar {
                let tabRect = convert(shownTabBar.bounds, from: shownTabBar)
                let sameBand = tabRect.minY <= itemsBand.maxY && tabRect.maxY >= itemsBand.minY
                barBand = sameBand ? tabRect.union(itemsBand)
                    : CGRect(x: bounds.minX, y: itemsBand.minY, width: bounds.width, height: itemsBand.height)
            } else {
                barBand = CGRect(x: bounds.minX, y: itemsBand.minY, width: bounds.width, height: itemsBand.height)
            }
            let clip = visibleClip(for: barBand)
            // Use `shownTabBar` only for clipping above, never for tint inheritance: items shown
            // beside a tinted tab bar take the toolbar/navigation tint, not the tab bar's tint.
            // When UIKit detaches `toolbar.toolbar`, still honor an explicit `toolbar.tintColor`.
            let traitsView: UIView = shownToolbar ?? toolbar.viewIfLoaded ?? self
            let explicitToolbarTint: UIColor? = shownToolbar == nil
                && toolbar.toolbar.tintColor != Self.defaultDetachedTint
                ? toolbar.toolbar.tintColor : nil
            let effectiveTint = explicitToolbarTint ?? traitsView.tintColor
            if traitsView.tintAdjustmentMode != .dimmed { restingTint = effectiveTint }
            for case let item as BadgeBarItem in items {
                guard !item.isHidden, item.paintBadge != nil else { continue }
                guard let frame = item.frame(in: self), !frame.isEmpty else { awaitingFrame = true; continue }
                let shared = Self.hasSharedBackground(item, in: items, isToolbar: true)
                item.placeBadge(in: self, frame: frame, clip: clip, traitsFrom: traitsView, tint: effectiveTint, sharedBackground: shared)
                if item.badgeView.superview === self { placed.insert(ObjectIdentifier(item.badgeView)) }
            }
        } else {
            if tintAdjustmentMode != .dimmed, superview?.tintAdjustmentMode != .dimmed { restingTint = tintColor }
            let top = (superview as? UINavigationBar)?.topItem
            let overflow = top?.overflowPresentationSource?.frame(in: self)
            let groups = [top?.leftBarButtonItems ?? [], top?.rightBarButtonItems ?? []]
            for group in groups {
                for case let item as BadgeBarItem in group {
                    guard !item.isHidden, item.paintBadge != nil else { continue }
                    guard let frame = item.frame(in: self), !frame.isEmpty else { awaitingFrame = true; continue }
                    guard overflow?.contains(CGPoint(x: frame.midX, y: frame.midY)) != true else { continue }
                    let navBand = bounds.union(frame)
                    let padTop = ceil(BarItemBadge.topOverhang)
                    let allowed = CGRect(x: navBand.minX, y: navBand.minY - padTop,
                                         width: navBand.width, height: navBand.height + padTop)
                    let shared = Self.hasSharedBackground(item, in: group, isToolbar: false)
                    item.placeBadge(in: self, frame: frame, clip: visibleClip(for: allowed), traitsFrom: self, sharedBackground: shared)
                    if item.badgeView.superview === self { placed.insert(ObjectIdentifier(item.badgeView)) }
                }
            }
        }
        for view in subviews where !placed.contains(ObjectIdentifier(view)) { view.removeFromSuperview() }
        if awaitingFrame { scheduleFrameRetry() } else { frameRetries = 0 }
    }
}
#else
typealias BadgeBarItem = UIBarButtonItem
#endif

/// UIKit keeps a bar item's original bitmap unchanged when its tint dims. This view hears the
/// bar's effective tint changes so only faces containing tint ink are baked again.
final class BarFaceTintView: UIView {
    var changed: (() -> Void)?
    override func tintColorDidChange() { super.tintColorDidChange(); changed?() }
}

extension NavigationHost {
    /// The stack whose bars display `nav`'s items: when a split collapses, a pushed
    /// column's items show in the list stack's navigation bar and toolbar (LLP 1127 §1).
    func ownerStack(of nav: UINavigationController) -> UINavigationController {
        #if os(iOS)
        if let s = split, s.isNested(nav) { return s.list }
        if let s = tabSplits.values.first(where: { $0.isNested(nav) }) { return s.list }
        #endif
        return nav
    }

    /// Whether the bar presenting `store`'s items is currently dimmed by UIKit.
    /// Reads `RouteController.arriving` before the route joins its stack so items
    /// created for an already-dimmed stack draw dimmed on first paint.
    func barDimmed(for store: any BarItemStore) -> Bool {
        #if os(iOS)
        if let dialog = store as? DialogBar {
            return dialog.navigationController?.navigationBar.tintAdjustmentMode == .dimmed
        }
        let route = (store as? RouteController) ?? ((store as? BottomToolbarItems)?.controller as? RouteController)
        guard let nav = route?.arriving ?? store.navigationController else { return false }
        let owner = ownerStack(of: nav)
        if store is BottomToolbarItems {
            return owner.toolbar?.tintAdjustmentMode == .dimmed
                || owner.navigationBar.tintAdjustmentMode == .dimmed
                || owner.viewIfLoaded?.tintAdjustmentMode == .dimmed
        }
        return owner.navigationBar.tintAdjustmentMode == .dimmed
        #else
        return (store as? RouteController)?.arriving?.navigationBar.tintAdjustmentMode == .dimmed
            || store.navigationController?.navigationBar.tintAdjustmentMode == .dimmed
        #endif
    }

    private func retintBarItems(in store: any BarItemStore, dimmed: Bool, onlyIfChanged: Bool = false) {
        for (id, made) in store.barItemsMade {
            if onlyIfChanged, store.barItemDimmed[id] == dimmed { continue }
            // The item's whole image: its authored box too, not the face alone (`Item.image`).
            // `image` draws the face again, so only a face with tint ink redraws here.
            if made.item.badge?.hasTintShare == true { made.bar.image = made.item.image(dimmed: dimmed) }
            #if os(tvOS)
            if let dot = made.item.dot, dot.tintShare != nil { made.bar.image = dot.image(dimmed: dimmed) }
            #endif
            if made.item.usesCompositedBadge, let ib = made.item.itemBadge, ib.bgTintShare != nil || ib.fgFollowsTint {
                made.bar.image = made.item.image(dimmed: dimmed)
            }
            store.barItemDimmed[id] = dimmed
        }
    }

    private func barRoutes(in nav: UINavigationController) -> [RouteController] {
        var routes: [RouteController] = []
        for vc in nav.viewControllers {
            if let route = vc as? RouteController { routes.append(route) }
            else if let nested = vc as? UINavigationController {
                routes.append(contentsOf: nested.viewControllers.compactMap { $0 as? RouteController })
            }
        }
        #if os(iOS)
        for s in [split].compactMap({ $0 }) + Array(tabSplits.values) where s.list === nav {
            for col in [s.supplementary, s.detail].compactMap({ $0 }) where s.isNested(col) {
                for case let route as RouteController in col.viewControllers where !routes.contains(where: { $0 === route }) {
                    routes.append(route)
                }
            }
        }
        #endif
        return routes
    }

    func retintBarFaces(for route: RouteController, in nav: UINavigationController, onlyIfChanged: Bool = false) {
        let owner = ownerStack(of: nav)
        let dimmed = owner.navigationBar.tintAdjustmentMode == .dimmed
        retintBarItems(in: route, dimmed: dimmed, onlyIfChanged: onlyIfChanged)
        #if os(iOS)
        if let bottom = route.bottomToolbar {
            let toolbarDimmed = owner.toolbar?.tintAdjustmentMode == .dimmed || dimmed
            retintBarItems(in: bottom, dimmed: toolbarDimmed, onlyIfChanged: onlyIfChanged)
        }
        #endif
    }

    func retintBarFaces(in nav: UINavigationController, onlyIfChanged: Bool = false) {
        let owner = ownerStack(of: nav)
        let dimmed = owner.navigationBar.tintAdjustmentMode == .dimmed
        #if os(iOS)
        let toolbarDimmed = owner.toolbar?.tintAdjustmentMode == .dimmed || dimmed
        #endif
        for route in barRoutes(in: owner) {
            retintBarItems(in: route, dimmed: dimmed, onlyIfChanged: onlyIfChanged)
            #if os(iOS)
            if let bottom = route.bottomToolbar {
                retintBarItems(in: bottom, dimmed: toolbarDimmed, onlyIfChanged: onlyIfChanged)
            }
            #endif
        }
    }

    #if os(iOS)
    func retintBarFaces(in dialogBar: DialogBar, onlyIfChanged: Bool = false) {
        let dimmed = dialogBar.navigationController?.navigationBar.tintAdjustmentMode == .dimmed
        retintBarItems(in: dialogBar, dimmed: dimmed, onlyIfChanged: onlyIfChanged)
    }
    #endif

    #if os(iOS)
    func badgeBar(of store: any BarItemStore) -> UIView? {
        let route = (store as? RouteController) ?? ((store as? BottomToolbarItems)?.controller as? RouteController)
        guard let nav = route?.arriving ?? store.navigationController else { return nil }
        return store is BottomToolbarItems ? ownerStack(of: nav).toolbar : shownBar(of: nav)
    }

    func ensureBadgeOverlay(for store: any BarItemStore, prepare: Bool) {
        if store is BottomToolbarItems, let nav = store.navigationController { layoutToolbarBadges(in: nav) }
        else if let bar = badgeBar(of: store), bar is UINavigationBar { BarBadgeOverlay.invalidate(in: bar, prepare: prepare) }
    }

    func updateBadgeOverlay(_ item: UIBarButtonItem, for shape: HeaderShape.Item, in store: any BarItemStore, accent: UIColor?) {
        guard let item = item as? BadgeBarItem else { return }
        let paints = shape.paintsAuthoredBadge
        guard paints || item.paintBadge != nil else { return }
        item.paintBadge = paints ? { bar, barTint, restingTint, frame, clip, sharedBackground in
            shape.paintBadge(for: frame, visibleBounds: clip, traits: bar.traitCollection,
                             dimmed: bar.tintAdjustmentMode == .dimmed,
                             rtl: bar.effectiveUserInterfaceLayoutDirection == .rightToLeft,
                             barTint: barTint, buttonAccent: accent,
                             restingBarTint: restingTint, sharedBackground: sharedBackground)
        } : nil
        ensureBadgeOverlay(for: store, prepare: paints)
    }

    func layoutToolbarBadges(in nav: UINavigationController) {
        let nav = ownerStack(of: nav)
        guard let stack = stacks[ObjectIdentifier(nav)],
              let owner = nav.tabBarController?.viewIfLoaded ?? nav.viewIfLoaded else { return }
        guard barTop(nav)?.toolbarItems?.contains(where: { ($0 as? BadgeBarItem)?.paintBadge != nil }) == true else {
            stack.toolbarBadges?.removeFromSuperview()
            stack.toolbarBadges = nil
            return
        }
        let overlay = (stack.toolbarBadges as? BarBadgeOverlay) ?? BarBadgeOverlay()
        overlay.toolbar = nav
        overlay.host = self
        stack.toolbarBadges = overlay
        overlay.mount(in: owner)
    }
    #endif
    /// Whether two item lists are the same items, in order.
    static func same(_ a: [UIBarButtonItem]?, _ b: [UIBarButtonItem]?) -> Bool {
        (a ?? []).elementsEqual(b ?? []) { $0 === $1 }
    }

    /// The item a header's control is drawn as in a bar that shows, if it is one.
    /// The bar that shows `controller`'s top route's items: nested in a
    /// split's list column, the detail's top shows them in that column's
    /// bar (LLP 1127 §1, item 2).
    func shownBar(of controller: UINavigationController) -> UINavigationBar {
        ownerStack(of: controller).navigationBar
    }
    func shownBarItem(_ id: UInt32) -> UIBarButtonItem? {
        #if os(iOS)
        if let (item, _) = bottomItem(id) { return item }
        if let item = shownDialogBars.lazy.compactMap({ $0.barItemsMade[id]?.bar }).first { return item }
        #endif
        return controllers.values.lazy.filter { $0.viewIfLoaded?.window != nil }.compactMap { $0.barItemsMade[id]?.bar }.first
    }
}
#endif
