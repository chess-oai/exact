// @ref LLP 1075.003 §3.7, §9.9 — what a root tab shows, read from the
// authored tab: its symbol, if it has one, its label (a text-only tab is a
// title alone), whether it is disabled, and its badge. UIKit's tab bar item
// is made from it (NavigationTabsIOS.swift) and AppKit's sidebar row
// (LLP 1115.002 D3, SidebarMac.swift). Which tabs a root has is
// NavigationTabs.swift's.
#if canImport(AppKit)
import AppKit
#else
import UIKit
#endif

package struct TabFace: Equatable {
    /// The symbol without a `.fill` ending: a bar chooses the variant it
    /// draws (UIKit's the filled one for the selected tab). An svg-only
    /// icon's path token (`FaceSymbol`, stage 9 A2) has no variant.
    /// `accessibilityDisabled`: `aria-disabled`, which reads as disabled
    /// and still presses.
    package let base: String?, title: String, disabled: Bool, accessibilityDisabled: Bool
    /// The title the bar draws under its glyph: the tab's own text; none where an
    /// image-only tab is named by `aria-label`, so UIKit centres the glyph alone;
    /// or, with no glyph at all, the name, which is all the tab has.
    package let barTitle: String
    /// The spoken title for assistive technology: authored label, else the tab's
    /// spoken words without `aria-hidden` inline runs (may be empty).
    package let spokenTitle: String
    /// A child image's bundled raster (`app:/…` or a bundle-relative name)
    /// where the tab has no symbol: drawn as the item's template glyph.
    package let raster: String?
    /// The picture the item draws while the tab is selected, where its raster
    /// says `selected-image`: UIKit cross-fades to it as the person selects,
    /// drags or hovers the tab. Nil draws `raster` in both states.
    package let selectedRaster: String?
    /// Whether `raster` is drawn in its own colours (the image says
    /// `-exact-symbol-rendering="multicolor"`), not the bar's tint.
    package let rasterOriginal: Bool
    /// A filled box holding a text among the tab's children: the item's
    /// badge (LLP 1075.003 §9.9), as the web paints it on the tab.
    package let badge: String?
    /// Spoken text of `badge` without `aria-hidden` runs, or `nil` when hidden.
    package let spokenBadge: String?
    /// An svg-only icon's token name (`icon.reply`) where the face says it:
    /// the agent's name for a path `base`.
    package let icon: String?
    /// Whether the tab spring-loads: it declares `springload="true"` and is neither disabled nor inert (LLP 1094.002 D5).
    package let springload: Bool
    package init(_ tab: NodeView) {
        var icon: String?, raster: String?, selectedRaster: String?, original = false
        var symbol: String?, label = tab.props["accessibilityLabel"] ?? "", drawn: String?, spoken: String? = tab.authoredLabel
        var badges: [(drawn: String, spoken: String?)] = []
        if tab.isNativeButton, let face = tab.face {
            // A native button's children are its face (LLP 1069.011.000 D1).
            symbol = face.symbol
            icon = face.symbolIcon
            if let title = face.title, !title.isEmpty {
                label = title; drawn = title
                if spoken == nil { spoken = face.accessibleTitle }
            }
            // Its children are its face and draw no views: the kernel reads its badge.
            if let badge = face.badge {
                let badgeSpoken = face.itemBadge != nil ? face.itemBadge?.accessibilityText : badge
                badges.append((badge, badgeSpoken))
            }
        }
        for child in tab.childNodes {
            if child.kind == "image", let name = child.faceSymbol { symbol = name }
            else if child.kind == "image", let source = child.props["imageSource"], Self.isLocalRaster(source) {
                raster = source
                original = child.style["symbol_rendering"]?.string == "multicolor"
                selectedRaster = child.props["selectedImage"].flatMap { Self.isLocalRaster($0) ? $0 : nil }
            }
            else if child.isParagraph, !child.drawnContent.isEmpty {
                label = child.drawnContent; drawn = child.drawnContent
                if spoken == nil { spoken = child.spokenContent }
            }
            else if let found = Self.badgeText(child) { badges.append(found) }
        }
        // One badge box, or none: two are not a badge.
        self.badge = badges.count == 1 ? badges[0].drawn : nil
        self.spokenBadge = badges.count == 1 ? badges[0].spoken : nil
        self.icon = icon
        self.raster = symbol == nil ? raster : nil
        self.selectedRaster = symbol == nil ? selectedRaster : nil
        self.rasterOriginal = symbol == nil && original
        base = symbol.map(Self.base)
        title = label
        // Only a tab with a glyph draws no title; a text-only tab has nothing else to show.
        barTitle = drawn ?? (base != nil || raster != nil ? "" : label)
        spokenTitle = spoken ?? label
        disabled = tab.disabled
        accessibilityDisabled = tab.ariaUnavailable
        springload = tab.props["springload"] == "true" && !tab.disabled && !tab.inert
    }
    /// The title the bar draws: `barTitle` once its glyph is there, else the
    /// name it holds, so a glyph that failed to load does not leave it blank.
    package func drawnTitle(glyph: Bool) -> String { glyph ? barTitle : title }
    /// Accessibility label for a `UITabBarItem` or `UITab`: non-nil whenever the
    /// spoken name differs from what the bar draws (an image-only tab with a label,
    /// an authored label, or an `aria-hidden` inline run, including `""`).
    package var accessibilityLabel: String? {
        if barTitle.isEmpty { return spokenTitle.isEmpty ? nil : spokenTitle }
        return spokenTitle == barTitle ? nil : spokenTitle
    }
    /// `symbol` without a `.fill` ending (`base`); a path token as it is.
    package static func base(_ symbol: String) -> String {
        symbol.hasSuffix(".fill") && !FaceSymbol.isCustom(symbol) ? String(symbol.dropLast(5)) : symbol
    }
    /// A source the bar can read without fetching: the app's own file or a
    /// bundled asset, never a `symbol:`, `data:` or remote one.
    static func isLocalRaster(_ source: String) -> Bool {
        !source.isEmpty && !source.hasPrefix("symbol:") && !source.hasPrefix("data:") && !source.contains("://")
    }

    #if canImport(UIKit)
    /// A tab bar's selected glyph for `base`: its `.fill` variant, nil for a
    /// path or a symbol without one.
    package static func filled(_ base: String) -> UIImage? {
        FaceSymbol.isCustom(base) ? nil : UIImage(systemName: base + ".fill")
    }
    /// `image` as a tab bar item's glyph: fitted in `points` square at the
    /// screen's scale and template-rendered, so the bar tints it as it tints
    /// an SF Symbol; `original` keeps its own colours instead. Nil for an
    /// empty image.
    package static func rasterImage(_ image: UIImage, points: CGFloat, original: Bool = false) -> UIImage? {
        guard points > 0, image.size.width > 0, image.size.height > 0 else { return nil }
        let fit = min(points / image.size.width, points / image.size.height)
        let size = CGSize(width: (image.size.width * fit).rounded(), height: (image.size.height * fit).rounded())
        let format = UIGraphicsImageRendererFormat.default()
        format.scale = UIScreen.main.scale
        let drawn = UIGraphicsImageRenderer(size: size, format: format).image { _ in image.draw(in: CGRect(origin: .zero, size: size)) }
        return drawn.withRenderingMode(original ? .alwaysOriginal : .alwaysTemplate)
    }
    #endif

    /// A shown box with a visible fill whose only child (views and flat
    /// leaves alike) is one shown, non-empty text: that text. A pill around
    /// a symbol and a label is not, nor a transparent box or text.
    private static func badgeText(_ box: NodeView) -> (drawn: String, spoken: String?)? {
        let shown = { (v: NodeView) in !v.isHidden && v.style["display"]?.string != "none" && v.shownAlpha > 0 }
        guard !box.isParagraph, box.kind != "image", shown(box),
              let fill = box.channels("background_color"), fill[3] > 0, !box.holdsFlatLeaves else { return nil }
        let children = box.childNodes
        guard children.count == 1, let text = children.first, text.isParagraph, shown(text),
              !text.drawnContent.isEmpty else { return nil }
        let spoken: String?
        if box.props["accessibilityElementsHidden"] == "true" {
            spoken = nil
        } else if let label = box.authoredLabel {
            spoken = label
        } else if text.props["accessibilityElementsHidden"] == "true" {
            spoken = nil
        } else if let label = text.authoredLabel {
            spoken = label
        } else {
            let words = text.spokenContent.trimmingCharacters(in: .whitespacesAndNewlines)
            spoken = words.isEmpty ? nil : words
        }
        return (text.drawnContent, spoken)
    }
}

private extension NodeView {
    #if canImport(AppKit)
    var shownAlpha: CGFloat { alphaValue }
    /// AppKit has no flat leaves: every child is a view.
    var holdsFlatLeaves: Bool { false }
    #else
    var shownAlpha: CGFloat { alpha }
    var holdsFlatLeaves: Bool { presenter?.flats.holdsLeaves(id) == true }
    #endif
}
