// A node's colour rows as AppKit and Core Graphics draw them, each in its own
// space (LLP 1100 D2), and the tint they resolve by. Moved out of
// NodeViewMac.swift (the 1,500-line cap).
#if os(macOS)
import AppKit

extension NodeView {
    /// Whether this view draws in the dark appearance. The **owning view's**
    /// appearance, not `NSAppearance.currentDrawing()`: `currentDrawing()`
    /// names whatever is drawing at that instant, and colours are not all
    /// applied inside a draw — a field's `textColor` is assigned in
    /// `applyStyle`. @ref LLP 1034 D2
    package var drawsDark: Bool {
        effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    }

    /// The four channels a colour row carries, resolved. A fixed colour is
    /// the four; a `light-dark()` pair is two fours and this picks one
    /// (LLP 1034 D1). Anything else is not a colour.
    package func channels(_ key: String, dark: Bool? = nil) -> [Double]? {
        style[key].flatMap { $0.channels(dark: dark ?? drawsDark, contrast: drawsHighContrast, elevated: window is SheetWindow, tint: ownTint(for: $0)) }
    }

    /// Whether any colour on this node is a pair — what says an appearance
    /// change is something to this view rather than nothing. A paragraph
    /// with no `text_color` row counts: its ink is the canvas text's (`paragraphSpec`).
    var hasSchemeColor: Bool {
        style.values.contains { $0.isSchemeColor || $0.isSchemeGradient || $0.containsSystemColor }
            || (isParagraph && (style["text_color"] ?? .null) == .null)
    }

    /// A system colour changed under this view (the accent, LLP 1095 D5):
    /// what it resolved is applied again, as for an appearance change; an
    /// untinted symbol follows the accent, so it counts too.
    func systemColorsChanged() {
        presenter?.navigation.stackSplit.recolor(self)
        reapplyColors(repaintNode: hasSchemeColor || hasSymbolLeaf || inlineText.contains(where: { $0.hasSchemeColor }))
        recolorFieldDecorations()
        if showsFocusRingLayer { updateAuthoredFocusRing() }
    }

    func reapplyColors(repaintNode: Bool = true) {
        if repaintNode {
            paragraphOwner.invalidateText()
            paragraphOwner.needsDisplay = true
            applyStyle(style)
            needsDisplay = true
        } else {
            refreshTextForAppearance()
        }
        presenter?.controls.appearanceChanged(self)
    }

    package func number(_ key: String, _ fallback: CGFloat = 0) -> CGFloat {
        if let n = style[key]?.number { return CGFloat(n) }
        return fallback
    }

    /// The colour of row `key` for a face Exact bakes into an image, as `channels` gives it: AppKit
    /// resolves the tint by the nearest accent wherever the node is (`carriedChannels` on UIKit)
    package func carriedChannels(_ key: String, dark: Bool) -> [Double]? { channels(key, dark: dark) }
    func textChannels(_ key: String, dark: Bool? = nil) -> [Double]? { style[key].flatMap { $0.textChannels(dark: dark ?? drawsDark, contrast: drawsHighContrast, tint: ownTint(for: $0)) } }
    package func color(_ key: String, _ fallback: NSColor) -> NSColor { cgColor(key).flatMap { NSColor(cgColor: $0) } ?? fallback }
    /// CSS `::placeholder { color }` (LLP 1104 D3); nil, the platform's.
    package var placeholderColor: NSColor? { cgColor("placeholder_color").flatMap { NSColor(cgColor: $0) } }
    /// CSS `::backdrop { background-color }` on a dialog (LLP 1035.001 D11); nil, the platform's.
    var backdropColor: NSColor? { cgColor("backdrop_color").flatMap { NSColor(cgColor: $0) } }
    /// A colour row as Core Graphics draws it (LLP 1100 D2).
    package func cgColor(_ key: String, dark: Bool? = nil) -> CGColor? { style[key].flatMap { $0.cgColor(dark: dark ?? drawsDark, contrast: drawsHighContrast, elevated: window is SheetWindow, tint: ownTint(for: $0)) } }

    /// The node whose `accent-color` is this view's tint: the nearest at or
    /// above it that sets one other than the tint itself, where that is a
    /// colour. Where it is `auto` there is none, so beneath it is the app's
    /// accent, as AppKit draws a control that sets no tint (LLP 1115.000 D3
    /// item 4). AppKit gives a view no tint to inherit, so it is read up the
    /// view chain.
    private var accentNode: NodeView? {
        var view: NSView? = self
        while let at = view {
            if let node = at as? NodeView, let row = node.style["accent_color"], !row.namesTint {
                return row.channels(dark: false) != nil ? node : nil
            }
            view = at.superview
        }
        return nil
    }

    /// @ref LLP 1115.000 D3.4 — an authored `accent-color` is its subtree's
    /// tint on the Mac too, as it is UIKit's inherited `tintColor` on iOS
    /// (LLP 1116.001 D2): every row beneath that names the tint
    /// (`AccentColor`, a symbol that names it, an `svg`'s paint) resolves by
    /// the nearest one, not only a control. Nil with none, or beneath a
    /// written `auto`: the app's accent. The colour follows the appearance
    /// it is asked in, as a `light-dark()` accent must. Reading it records
    /// whose it was (`tintSource`), so a move under another accent is known
    /// (`retint`).
    package var nearestAccent: NSColor? {
        let node = accentNode
        tintSource = node.map(ObjectIdentifier.init)
        // The app's accent where no authored one reaches: the theme's
        // `AccentColor`, if it sets one (LLP 1095 D4), else the system's
        guard let node else { return ThemeRoles.color("AccentColor", in: self) }
        return NSColor(name: nil) { [weak node] appearance in
            let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            return node?.style["accent_color"]?.channels(dark: dark).map(TextEngine.color) ?? .controlAccentColor
        }
    }

    /// This node's `accent-color` changed: everything beneath it that names
    /// the tint resolves again. UIKit says so itself (`tintColorDidChange`);
    /// AppKit has no tint, so the subtree is walked. The node's own rows are
    /// applied by the style change that brought this; its lines and its focus
    /// ring, which keep resolved colours, are not.
    func accentChanged() {
        recolorTintedPaint()
        for child in subviews { NodeView.retint(under: child, changed: true) }
    }
    /// Mounted or moved in a live window: what is above it may be another
    /// accent, for it and for what it holds.
    func retintSubtree() { NodeView.retint(under: self, changed: false) }
    private static func retint(under view: NSView, changed: Bool) {
        (view as? NodeView)?.retint(changed: changed)
        for child in view.subviews { retint(under: child, changed: changed) }
    }
    /// What takes the tint here, applied again by the accent now above it:
    /// its lines and focus ring (`recolorTintedPaint`), then its rows, its
    /// inline runs, its symbol and an `svg`'s paints, unless it names none or
    /// the accent above is the node's it last resolved by and that node's
    /// accent did not change.
    func retint(changed: Bool = false) {
        recolorTintedPaint()
        guard kind == "svg" || hasSymbolLeaf || style.values.contains(where: \.namesTint) || inlineText.contains(where: \.namesTint) else { return }
        guard changed || accentNode.map(ObjectIdentifier.init) != tintSource else { return }
        if kind == "svg" { presenter?.svg?.reappear(id, dark: drawsDark, clock: presenter?.session?.clock, tint: viewTint) }
        reapplyColors()
    }
    /// The colours this node keeps resolved that may take an accent, though
    /// it names no tint itself (an `AccentColor` it inherits): its lines,
    /// through what they reach, and its focus ring. `tintSource` records no
    /// accent for them, so they resolve again on every move and accent change.
    private func recolorTintedPaint() {
        recolorFieldDecorations()
        if showsFocusRingLayer { updateAuthoredFocusRing() }
    }
    /// Maintain presenter-wide counts of decorated and accent-bearing nodes
    /// so move hooks skip ancestor walks and subtree retints when none exist.
    func noteStyleCounts(from oldValue: NodeStyle) {
        if oldValue["text_decoration_line"] != style["text_decoration_line"] {
            let had = oldValue["text_decoration_line"]?.string.map { !$0.isEmpty && $0 != "none" } ?? false
            let has = style["text_decoration_line"]?.string.map { !$0.isEmpty && $0 != "none" } ?? false
            if had != has { presenter?.decoratedNodeCount += has ? 1 : -1 }
            Self.textTemplateEpoch &+= 1
        } else if oldValue["text_decoration_style"] != style["text_decoration_style"]
            || oldValue["text_decoration_color"] != style["text_decoration_color"]
            || oldValue["text_decoration_thickness"] != style["text_decoration_thickness"] {
            Self.textTemplateEpoch &+= 1
        }
        if oldValue["accent_color"] != style["accent_color"] {
            let had = oldValue["accent_color"] != nil, has = style["accent_color"] != nil
            if had != has { presenter?.accentNodeCount += has ? 1 : -1 }
        }
    }
    func releaseStyleCounts() {
        if let lines = style["text_decoration_line"]?.string, !lines.isEmpty, lines != "none" { presenter?.decoratedNodeCount -= 1 }
        if style["accent_color"] != nil { presenter?.accentNodeCount -= 1 }
        if symbolView != nil { presenter?.symbolNodeCount -= 1 }
    }
}
#endif
