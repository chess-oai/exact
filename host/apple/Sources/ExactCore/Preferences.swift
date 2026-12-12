import Foundation
#if canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// The `exact_set_preferences` wire bits (runner/src/viewport.rs). Hosts read
/// their own environment; this value encodes it without finding an app or screen.
public struct Preferences: OptionSet, Sendable {
    public let rawValue: UInt32
    public init(rawValue: UInt32) { self.rawValue = rawValue }
    public static let reducedMotion = Self(rawValue: 1 << 0)
    public static let reducedTransparency = Self(rawValue: 1 << 1)
    public static let contrastMore = Self(rawValue: 1 << 2)
    public static let contrastLess = Self(rawValue: 1 << 3)
    public static let dark = Self(rawValue: 1 << 4)
    public static let coarsePointer = Self(rawValue: 1 << 5)
    public static let noPointer = Self(rawValue: 1 << 6)
    public static let noHover = Self(rawValue: 1 << 7)
    public static let p3 = Self(rawValue: 1 << 8)
    public static let rec2020 = Self(rawValue: 2 << 8)
    public static let highDynamicRange = Self(rawValue: 1 << 10)
    public static let boldText = Self(rawValue: 1 << 14)
    public static let screenReaderOff = Self(rawValue: 1 << 17)
    public static let screenReaderOn = Self(rawValue: 2 << 17)
    public static let extraCoarsePointer = Self(rawValue: 1 << 25)
    public static let extraFinePointer = Self(rawValue: 1 << 26)
    public static let extraHover = Self(rawValue: 1 << 27)
    public static let fullscreen = Self(rawValue: 1 << 28)

    public static let inputMask: Self = [.coarsePointer, .noPointer, .noHover, .extraCoarsePointer, .extraFinePointer, .extraHover]

    /// Input bits normalized as `runner/src/viewport.rs` does: extra bits implied by
    /// the primary input are stripped so canonical equality holds.
    public var normalizedInput: Self {
        var bits = intersection(.inputMask)
        if !bits.contains(.noPointer) {
            bits.remove(bits.contains(.coarsePointer) ? .extraCoarsePointer : .extraFinePointer)
        }
        if !bits.contains(.noHover) { bits.remove(.extraHover) }
        return bits
    }

    public static func parseAnyPointer(_ value: String) -> UInt8? {
        let words = value.split(whereSeparator: \.isWhitespace).map(String.init)
        switch words {
        case ["none"]: return 0
        case ["coarse"]: return 1
        case ["fine"]: return 2
        case ["coarse", "fine"], ["fine", "coarse"]: return 3
        default: return nil
        }
    }

    private static func anyPointerKeyword(_ mask: UInt8) -> String {
        switch mask & 3 {
        case 0: return "none"
        case 1: return "coarse"
        case 2: return "fine"
        default: return "coarse fine"
        }
    }

    /// Apply `any-pointer` and `any-hover` overrides against the effective primary
    /// input bits (LLP 1069.000 D6), refusing combinations that exclude the primary.
    public func applyingAnyInput(pointerSet: Bool, hoverSet: Bool, anyPointer: UInt8?, anyHover: Bool?) -> (value: Self?, error: String?) {
        var next = normalizedInput
        let primaryPtr: UInt8 = next.contains(.noPointer) ? 0 : next.contains(.coarsePointer) ? 1 : 2
        let primaryKeyword = next.contains(.noPointer) ? "none" : next.contains(.coarsePointer) ? "coarse" : "fine"
        if let ap = anyPointer {
            if (ap & primaryPtr) != primaryPtr {
                return (nil, "prefer: any-pointer \(Self.anyPointerKeyword(ap)): must include the primary pointer (\(primaryKeyword))")
            }
            next.subtract([.extraCoarsePointer, .extraFinePointer])
            let extra = ap & ~primaryPtr
            if (extra & 1) != 0 { next.insert(.extraCoarsePointer) }
            if (extra & 2) != 0 { next.insert(.extraFinePointer) }
        } else if pointerSet {
            next.subtract([.extraCoarsePointer, .extraFinePointer])
        }
        if let ah = anyHover {
            if !ah && !next.contains(.noHover) {
                return (nil, "prefer: any-hover none: cannot be none while the primary input hovers")
            }
            if ah && next.contains(.noHover) { next.insert(.extraHover) } else { next.remove(.extraHover) }
        } else if hoverSet {
            next.remove(.extraHover)
        }
        return (next.normalizedInput, nil)
    }

    /// Canonical `(any-pointer, any-hover)` keywords derived from primary + extra bits.
    public var anyInputKeywords: (pointer: String, hover: String) {
        let primaryPtr: UInt8 = contains(.noPointer) ? 0 : contains(.coarsePointer) ? 1 : 2
        let extraPtr: UInt8 = (contains(.extraCoarsePointer) ? 1 : 0) | (contains(.extraFinePointer) ? 2 : 0)
        let hovers = !contains(.noHover) || contains(.extraHover)
        return (Self.anyPointerKeyword(primaryPtr | extraPtr), hovers ? "hover" : "none")
    }

    public enum DisplayMode: UInt32, Sendable {
        case standalone, browser, fullscreen, minimalUI, windowControlsOverlay, pictureInPicture, tabbed
    }
    public static func displayMode(_ mode: DisplayMode) -> Self { Self(rawValue: mode.rawValue << 11) }
    /// CSS's `pointer` and `hover` for the primary input (Media Queries 4
    /// §7.1–7.2): a mouse or trackpad is `fine` and hovers, a finger is
    /// `coarse` and does not, a remote's focus engine points at nothing. A
    /// touch screen with a pointing device attached (an iPad with a trackpad
    /// or mouse) answers as the pointing device, and adds `extraCoarsePointer`
    /// when a touch screen is present beside it (LLP 1069.000 D1).
    public static func primaryInput(touchScreen: Bool, focusEngine: Bool = false, pointingDevice: Bool = false, touchScreenPresent: Bool = false) -> Self {
        if focusEngine { return [.noPointer, .noHover] }
        if touchScreen && !pointingDevice { return [.coarsePointer, .noHover] }
        if touchScreen && pointingDevice && touchScreenPresent { return .extraCoarsePointer }
        return []
    }
    /// The device class's input with no pointing device attached.
    public static var platformInput: Self {
        #if os(tvOS)
        primaryInput(touchScreen: false, focusEngine: true)
        #elseif os(iOS) || os(watchOS)
        primaryInput(touchScreen: true)
        #else
        primaryInput(touchScreen: false)
        #endif
    }
    public init(reducedMotion: Bool, reducedTransparency: Bool, contrast: String,
                dark: Bool, input: Self = .platformInput, gamut: String,
                highDynamicRange: Bool, displayMode: DisplayMode = .standalone, boldText: Bool,
                screenReader: String = "unknown", fullscreen: Bool = false) {
        self = input.union(Self.displayMode(displayMode))
        if reducedMotion { insert(.reducedMotion) }
        if reducedTransparency { insert(.reducedTransparency) }
        if contrast == "more" || contrast == "custom" { insert(.contrastMore) }
        if contrast == "less" || contrast == "custom" { insert(.contrastLess) }
        if dark { insert(.dark) }
        if gamut == "p3" { insert(.p3) }
        if gamut == "rec2020" { insert(.rec2020) }
        if highDynamicRange { insert(.highDynamicRange) }
        if boldText { insert(.boldText) }
        if screenReader == "off" { insert(.screenReaderOff) }
        if screenReader == "on" { insert(.screenReaderOn) }
        if fullscreen { insert(.fullscreen) }
    }
}

#if canImport(UIKit) && !os(watchOS)
extension Preferences {
    /// The extension's supplied traits and accessibility settings. No UIScreen
    /// lookup: pass the destination traits, including their display scale.
    public init(traits: UITraitCollection,
                reducedMotion: Bool = UIAccessibility.isReduceMotionEnabled,
                reducedTransparency: Bool = UIAccessibility.isReduceTransparencyEnabled,
                increasedContrast: Bool = UIAccessibility.isDarkerSystemColorsEnabled,
                boldText: Bool = UIAccessibility.isBoldTextEnabled,
                screenReader: Bool = UIAccessibility.isVoiceOverRunning,
                highDynamicRange: Bool = false, displayMode: DisplayMode = .standalone) {
        self.init(reducedMotion: reducedMotion, reducedTransparency: reducedTransparency,
                  contrast: increasedContrast ? "more" : "no-preference", dark: traits.userInterfaceStyle == .dark,
                  gamut: traits.displayGamut == .P3 ? "p3" : "srgb", highDynamicRange: highDynamicRange,
                  displayMode: displayMode, boldText: boldText, screenReader: screenReader ? "on" : "off")
    }
}
extension SessionFacts {
    public init(traits: UITraitCollection, rootFontSize: Double = Double(defaultRootFontSize),
                textResidencyBytes: Int = 2 * 1024 * 1024) {
        self.init(displayScale: traits.displayScale, preferences: Preferences(traits: traits),
                  rootFontSize: rootFontSize, textResidencyBytes: textResidencyBytes)
    }
}
#endif
