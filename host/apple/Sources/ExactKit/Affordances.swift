// LLP 1077 §5: what Apple's platforms draw and feel that CSS has no name
// for, declared as rows (LLP 1001): an SF Symbol's rendering mode, palette,
// variable value and effects (D10–D12), and the feedback a press makes and
// `haptic()` plays (D14). The iOS-only ones (scroll edge, pointer hover,
// Smart Invert, numerals that roll) are `IOS/AffordancesIOS.swift`.
import ObjectiveC
#if os(iOS) || os(tvOS)
import UIKit
package typealias SymbolImage = UIImage
typealias SymbolConfig = UIImage.SymbolConfiguration
#else
import AppKit
package typealias SymbolImage = NSImage
typealias SymbolConfig = NSImage.SymbolConfiguration
#endif

extension NodeView {
    /// A page symbol takes its presented computed color (LLP 1081 stage 2).
    var symbolInk: PlatformColor? {
        #if os(macOS)
        return channels("text_color").map(TextEngine.color) ?? .textColor
        #else
        return channels("text_color").map(TextEngine.color) ?? .label
        #endif
    }
    /// The ink it is drawn in: its computed colour, or as a list cell's
    /// image (iOS's custom grouped row) its tint, which the sheet sets, as
    /// UIKit tints a cell's image (`GroupedListIOS.swift`'s standard cell).
    var drawnSymbolInk: PlatformColor? {
        drawsListSymbol ? channels("tint_color").map(TextEngine.color) ?? inheritedTint : symbolInk
    }
    /// Whether a colour row is the platform's accent (`AccentColor`, iOS's
    /// inherited `tintColor`) rather than a colour of its own. An unset
    /// `tint-color` is its initial value, `AccentColor`.
    package func followsTint(_ key: String) -> Bool { style[key].map { $0.tintAlpha != nil } ?? (key == "tint_color") }
    /// The platform tint used by a native control’s symbol.
    var inheritedTint: PlatformColor {
        #if os(iOS) || os(tvOS)
        return tintColor
        #else
        return viewTint ?? .controlAccentColor
        #endif
    }

    #if os(iOS) || os(tvOS)
    /// Explicit ink belongs to the image, leaving the view's tint and adjustment inherited.
    /// SF Symbol ink stays dynamic; a path's bitmap is painted again when its tint changes.
    func inkSymbolView(_ image: UIImage?) {
        guard let view = symbolView else { return }
        if faceSymbol.map(FaceSymbol.isOriginal) == true { view.image = image; return }
        let follows = inkTintShare == 1 || style["symbol_rendering"]?.string == "palette" && style["symbol_palette"]?.namesTint == true
        var ink = follows ? nil : inkTintShare.map(SystemColor.tint) ?? drawnSymbolInk
        // Draw no ink over an image its configuration colours, which the ink would flatten to one colour: the ink is
        // its view's tint instead, which a multicolour symbol's tinted layers take
        if configurationColours { view.tintColor = ink; ink = nil } else if view.tintColor != nil { view.tintColor = nil }
        let path = props["symbolPath"] != nil
        if path, ink != nil {
            if let share = inkTintShare { ink = tintColor.withAlphaComponent(share) }
            ink = ink?.resolvedColor(with: traitCollection)
        }
        let state = SymbolEffectState.of(view)
        if state.inkSource !== image || state.inkColor != ink {
            state.inkSource = image; state.inkColor = ink
            state.inkImage = ink.flatMap { color in
                image.flatMap { path ? inkedPathImage($0, color: color) : $0.withTintColor(color, renderingMode: .alwaysOriginal) }
            } ?? image
        }
        if view.image !== state.inkImage { view.image = state.inkImage }
    }

    /// The share of the tint the symbol's ink is, nil where it is a colour of its own: a list cell's
    /// image's `tint-color` (unset, the tint itself), else its `color` (unset, the label colour)
    var inkTintShare: Double? {
        let base = drawsListSymbol ? style["tint_color"].map { $0.tintAlpha } ?? 1 : style["text_color"]?.tintAlpha
        return base.map { $0 * accentTintShare }
    }
    #endif

    /// Whether it is drawn as a list cell's image (iOS's custom grouped row).
    var drawsListSymbol: Bool {
        #if os(iOS) || os(tvOS)
        listSymbol
        #else
        false
        #endif
    }
    /// The template's shape, independent of ink.
    var symbolLookKey: String {
        [style["symbol_rendering"]?.string ?? "", "\(number("symbol_value", -1))", "\(drawsListSymbol)"].joined(separator: "|")
    }

    #if os(iOS) || os(tvOS)
    /// The point size whose large scale UIKit's list cell draws its image at
    /// at each accessibility text size: a star measured on iOS 27.0 under the
    /// system's text size (ink 30.33, 35, 34.33, 40.33 and 45.33 points wide,
    /// 23.67 at the default's 17), about 0.76 of the checkmark accessory's
    /// growth, stepping back at AX3 as it does.
    static let listSymbolPoints: [UIContentSizeCategory: CGFloat] = [
        .accessibilityMedium: 21.78, .accessibilityLarge: 25.14, .accessibilityExtraLarge: 24.66,
        .accessibilityExtraExtraLarge: 28.97, .accessibilityExtraExtraExtraLarge: 32.56,
    ]
    #endif
    /// Shape belongs to the cached image; paint can change without replacing it.
    func symbolShape(_ base: SymbolConfig) -> SymbolConfig {
        #if os(iOS) || os(tvOS)
        // At an accessibility size UIKit draws a list cell's image smaller
        // than the text's large scale (`listSymbolPoints`).
        guard drawsListSymbol else { return base }
        let sized = Self.listSymbolPoints[traitCollection.preferredContentSizeCategory].map { base.applying(SymbolConfig(pointSize: $0)) } ?? base
        return sized.applying(SymbolConfig(scale: .large))
        #else
        return base
        #endif
    }

    /// Whether the symbol's configuration colours its image (`symbolConfiguration`): an SF Symbol drawn
    /// hierarchical, multicolour or in a palette with colours. A path or an asset, or an empty palette, takes
    /// none of those colours. Ink drawn over such an image (`withTintColor`) flattens its layers to one colour
    /// (iOS 27.1).
    var configurationColours: Bool {
        guard props["symbolPath"] == nil, props["symbolName"]?.isEmpty == false else { return false }
        switch style["symbol_rendering"]?.string {
        case "hierarchical", "multicolor": return true
        case "palette": return style["symbol_palette"]?.array?.isEmpty == false
        default: return false
        }
    }

    /// The symbol's configuration: its size and weight, then its rendering
    /// mode (D10) — hierarchical in the tint, a palette, or multicolor.
    /// `face`: as a native control's face draws it, without the page's ink.
    func symbolConfiguration(_ base: SymbolConfig, face: Bool = false) -> SymbolConfig {
        #if os(iOS) || os(tvOS)
        // A face is baked into a bitmap, in the tint as a value (`carriedTint`); else the tint as UIKit
        // draws it (`SystemColor.tint`), which follows the view the symbol is drawn in
        let tint = face ? carriedTint : inkTintShare.map(SystemColor.tint) ?? drawnSymbolInk ?? SystemColor.tint(accentTintShare)
        #else
        let tint = (face ? nil : drawnSymbolInk) ?? inheritedTint
        #endif
        let base = symbolShape(base)
        switch style["symbol_rendering"]?.string {
        case "hierarchical": return base.applying(SymbolConfig(hierarchicalColor: tint))
        case "multicolor": return base.applying(SymbolConfig.preferringMulticolor())
        case "palette":
            let colors = (style["symbol_palette"]?.array ?? []).compactMap { c -> PlatformColor? in
                #if os(iOS) || os(tvOS)
                if face { return c.channels(dark: drawsDark, contrast: drawsHighContrast, elevated: drawsElevated, tint: c.namesTint ? carriedTint : nil).map(TextEngine.color) }
                if let alpha = c.tintAlpha { return SystemColor.tint(alpha * accentTintShare) }
                return c.channels(dark: drawsDark, contrast: drawsHighContrast, elevated: drawsElevated).map(TextEngine.color)
                #else
                return c.channels(dark: drawsDark, contrast: drawsHighContrast, elevated: drawsElevated, tint: ownTint(for: c)).map(TextEngine.color)
                #endif
            }
            return colors.isEmpty ? base : base.applying(SymbolConfig(paletteColors: colors))
        default: return base
        }
    }

    /// A native control configures its own image in the control tint.
    package var faceImage: SymbolImage? {
        guard props["symbolPath"] == nil, let name = props["symbolName"], !name.isEmpty else { return image }
        let points = number("font_size", PageFacts.defaultRootFontSize), weight = number("font_weight", 400)
        return points > 0 ? symbolImage(name, symbolConfiguration(SymbolMeasure.configuration(points: points, weight: weight), face: true)) : nil
    }

    /// A symbol by name in that configuration, at its variable value (D11)
    /// when it has one.
    func symbolImage(_ name: String, _ config: SymbolConfig) -> SymbolImage? {
        let value = number("symbol_value", -1)
        #if os(iOS) || os(tvOS)
        if value >= 0 { return UIImage(systemName: name, variableValue: Double(value), configuration: config) }
        return UIImage(systemName: name, withConfiguration: config)
        #else
        let image = value >= 0
            ? NSImage(systemSymbolName: name, variableValue: Double(value), accessibilityDescription: nil)
            : NSImage(systemSymbolName: name, accessibilityDescription: nil)
        return image?.withSymbolConfiguration(config)
        #endif
    }

    /// A new symbol on its view: with `-exact-symbol-effect: replace`, the
    /// platform's replace transition (D12); else at once.
    func showSymbol(_ image: SymbolImage?, on leaf: SymbolLeaf) {
        if style["symbol_effect"]?.string == "replace", let image, leaf.image != nil {
            leaf.setSymbolImage(image, contentTransition: .replace)
        } else {
            leaf.image = image
        }
    }

    /// `symbolEffectValue`'s presence picks the effect's form, as SwiftUI's `value:` and `isActive:` do (D12): with
    /// it, an effect with a discrete form plays once each time the value changes; without it, or with no discrete
    /// form (scale), an effect with an indefinite form runs while set. The forms are the Symbols framework's
    /// `DiscreteSymbolEffect` and `IndefiniteSymbolEffect` conformances.
    func applySymbolEffect(_ leaf: SymbolLeaf) {
        let effect = style["symbol_effect"]?.string ?? "none"
        let value = props["symbolEffectValue"]
        let state = SymbolEffectState.of(leaf)
        let running = value != nil && Self.hasDiscreteForm(effect) ? "none" : effect
        // A new effect ends the old one's play, a once-per-change play still in flight included. With default options
        // UIKit plays bounce, wiggle, rotate and breathe once; their indefinite form is asked for as a repeat.
        if state.effect != effect || state.running != running {
            state.endEffect(on: leaf)
            (state.effect, state.running) = (effect, running)
            switch running {
            case "pulse": leaf.addSymbolEffect(.pulse)
            case "variable-color": leaf.addSymbolEffect(.variableColor.iterative)
            case "scale": leaf.addSymbolEffect(.scale.up)
            case "bounce": if #available(iOS 18.0, macOS 15.0, tvOS 18.0, *) { leaf.addSymbolEffect(.bounce, options: .repeat(.periodic)) }
            case "wiggle": if #available(iOS 18.0, macOS 15.0, tvOS 18.0, *) { leaf.addSymbolEffect(.wiggle, options: .repeat(.periodic)) }
            case "breathe": if #available(iOS 18.0, macOS 15.0, tvOS 18.0, *) { leaf.addSymbolEffect(.breathe, options: .repeat(.continuous)) }
            case "rotate": if #available(iOS 18.0, macOS 15.0, tvOS 18.0, *) { leaf.addSymbolEffect(.rotate, options: .repeat(.continuous)) }
            default: break
            }
        }
        defer { state.value = value }
        guard running == "none", state.value != nil, value != state.value else { return }
        switch effect {
        case "bounce": leaf.addSymbolEffect(.bounce, options: .nonRepeating)
        case "pulse": leaf.addSymbolEffect(.pulse, options: .nonRepeating)
        case "variable-color": leaf.addSymbolEffect(.variableColor.iterative, options: .nonRepeating)
        case "wiggle": if #available(iOS 18.0, macOS 15.0, tvOS 18.0, *) { leaf.addSymbolEffect(.wiggle, options: .nonRepeating) }
        case "breathe": if #available(iOS 18.0, macOS 15.0, tvOS 18.0, *) { leaf.addSymbolEffect(.breathe, options: .nonRepeating) }
        case "rotate": if #available(iOS 18.0, macOS 15.0, tvOS 18.0, *) { leaf.addSymbolEffect(.rotate, options: .nonRepeating) }
        default: break
        }
    }

    /// Whether the effect has a discrete form: every one but scale and replace.
    static func hasDiscreteForm(_ effect: String) -> Bool { !["none", "scale", "replace"].contains(effect) }

    /// `-exact-press-haptic` (D14): host-owned, at the press, as `-exact-press-scale`.
    func pressHaptic() {
        guard let kind = style["press_haptic"]?.string, kind != "none" else { return }
        Haptics.play(kind)
    }
}

#if os(iOS) || os(tvOS)
typealias SymbolLeaf = UIImageView
#else
typealias SymbolLeaf = NSImageView
#endif

/// A symbol view's effect, the one it runs while set, and the last
/// `symbolEffectValue` it saw, kept on the view.
final class SymbolEffectState {
    var effect = "none", running = "none"
    var value: String?
    func endEffect(on leaf: SymbolLeaf) {
        leaf.removeAllSymbolEffects(options: .default, animated: false)
        (effect, running, value) = ("none", "none", nil)
    }
    var pathTemplate: SymbolImage?
    var pathTemplateGeometry: (size: CGSize, crop: CGRect)?
    func clearPathTemplate() {
        pathTemplate = nil
        pathTemplateGeometry = nil
    }
    var inkSource: SymbolImage?, inkImage: SymbolImage?
    var inkColor: PlatformColor?
    private static var key = 0
    static func of(_ leaf: SymbolLeaf) -> SymbolEffectState {
        if let s = objc_getAssociatedObject(leaf, &key) as? SymbolEffectState { return s }
        let s = SymbolEffectState()
        objc_setAssociatedObject(leaf, &key, s, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return s
    }
}

/// The platform's haptics (LLP 1077 D14): `-exact-press-haptic`'s kinds and
/// `haptic()`'s, which adds success, warning and error. macOS plays on a
/// Force Touch trackpad.
package enum Haptics {
    package static func play(_ kind: String) {
        #if os(tvOS)
        // tvOS has no haptics.
        #elseif os(iOS)
        switch kind {
        case "selection": UISelectionFeedbackGenerator().selectionChanged()
        case "success": UINotificationFeedbackGenerator().notificationOccurred(.success)
        case "warning": UINotificationFeedbackGenerator().notificationOccurred(.warning)
        case "error": UINotificationFeedbackGenerator().notificationOccurred(.error)
        case "impact-light": UIImpactFeedbackGenerator(style: .light).impactOccurred()
        case "impact-heavy": UIImpactFeedbackGenerator(style: .heavy).impactOccurred()
        case "impact-soft": UIImpactFeedbackGenerator(style: .soft).impactOccurred()
        case "impact-rigid": UIImpactFeedbackGenerator(style: .rigid).impactOccurred()
        case "impact-medium", "impact": UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        default: fputs("exact: haptic \(kind) is not one this platform plays\n", stderr)
        }
        #else
        let pattern: NSHapticFeedbackManager.FeedbackPattern = kind == "selection" ? .alignment : kind.hasPrefix("impact") ? .levelChange : .generic
        NSHapticFeedbackManager.defaultPerformer.perform(pattern, performanceTime: .now)
        #endif
    }
}
