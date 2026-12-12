// @ref LLP 1095 D3 — the platform colours a row may name: the documented
// class colours of `UIColor` and `NSColor` that are not deprecated, by their
// Objective-C names (`systemTealColor`), each where its SDK declares it.
// Apple's lists: UIKit's "UI element colors" and "Standard colors"
// (https://developer.apple.com/documentation/uikit/ui-element-colors,
// https://developer.apple.com/documentation/uikit/standard-colors) and
// AppKit's NSColor "UI element colors" and "Standard colors"
// (https://developer.apple.com/documentation/appkit/nscolor). A name off the
// list is no colour, as an unknown one is: the row's fallback shows. A colour
// a later OS adds is added here.
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

package enum SystemColorNames {
    /// The documented class colour `name` names on this platform, else nil.
    package static func color(_ name: String) -> PlatformColor? {
        if let fixed = fixed(name) { return fixed }
        #if os(macOS)
        return appKit(name)
        #elseif os(watchOS)
        return nil
        #else
        return uiKit(name)
        #endif
    }

    /// The fixed colours, on every platform.
    private static func fixed(_ name: String) -> PlatformColor? {
        switch name {
        case "blackColor": .black
        case "blueColor": .blue
        case "brownColor": .brown
        case "clearColor": .clear
        case "cyanColor": .cyan
        case "darkGrayColor": .darkGray
        case "grayColor": .gray
        case "greenColor": .green
        case "lightGrayColor": .lightGray
        case "magentaColor": .magenta
        case "orangeColor": .orange
        case "purpleColor": .purple
        case "redColor": .red
        case "whiteColor": .white
        case "yellowColor": .yellow
        default: nil
        }
    }

    #if os(iOS) || os(tvOS) || os(visionOS)
    private static func uiKit(_ name: String) -> UIColor? {
        switch name {
        case "systemRedColor": .systemRed
        case "systemOrangeColor": .systemOrange
        case "systemYellowColor": .systemYellow
        case "systemGreenColor": .systemGreen
        case "systemMintColor": .systemMint
        case "systemTealColor": .systemTeal
        case "systemCyanColor": .systemCyan
        case "systemBlueColor": .systemBlue
        case "systemIndigoColor": .systemIndigo
        case "systemPurpleColor": .systemPurple
        case "systemPinkColor": .systemPink
        case "systemBrownColor": .systemBrown
        case "systemGrayColor": .systemGray
        case "tintColor": .tintColor
        case "labelColor": .label
        case "secondaryLabelColor": .secondaryLabel
        case "tertiaryLabelColor": .tertiaryLabel
        case "quaternaryLabelColor": .quaternaryLabel
        case "linkColor": .link
        case "placeholderTextColor": .placeholderText
        case "separatorColor": .separator
        case "opaqueSeparatorColor": .opaqueSeparator
        default: iOSOnly(name)
        }
    }

    /// What UIKit declares on iOS and not on tvOS. On tvOS, supply dynamic
    /// light/dark equivalents matching Apple's UIKit palette so background,
    /// fill, and gray roles follow interface style alongside `.label` (#4039).
    private static func iOSOnly(_ name: String) -> UIColor? {
        #if os(tvOS)
        return tvOSDynamic(name)
        #else
        switch name {
        case "systemGray2Color": return .systemGray2
        case "systemGray3Color": return .systemGray3
        case "systemGray4Color": return .systemGray4
        case "systemGray5Color": return .systemGray5
        case "systemGray6Color": return .systemGray6
        case "systemBackgroundColor": return .systemBackground
        case "secondarySystemBackgroundColor": return .secondarySystemBackground
        case "tertiarySystemBackgroundColor": return .tertiarySystemBackground
        case "systemGroupedBackgroundColor": return .systemGroupedBackground
        case "secondarySystemGroupedBackgroundColor": return .secondarySystemGroupedBackground
        case "tertiarySystemGroupedBackgroundColor": return .tertiarySystemGroupedBackground
        case "systemFillColor": return .systemFill
        case "secondarySystemFillColor": return .secondarySystemFill
        case "tertiarySystemFillColor": return .tertiarySystemFill
        case "quaternarySystemFillColor": return .quaternarySystemFill
        case "lightTextColor": return .lightText
        case "darkTextColor": return .darkText
        default: return nil
        }
        #endif
    }

    #if os(tvOS)
    private static func dynamic(light: UIColor, dark: UIColor) -> UIColor {
        UIColor { $0.userInterfaceStyle == .dark ? dark : light }
    }

    private static func srgb(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1) -> UIColor {
        UIColor(red: r / 255, green: g / 255, blue: b / 255, alpha: a)
    }

    private static func tvOSDynamic(_ name: String) -> UIColor? {
        switch name {
        case "systemBackgroundColor": return dynamic(light: .white, dark: .black)
        case "secondarySystemBackgroundColor": return dynamic(light: srgb(242, 242, 247), dark: srgb(28, 28, 30))
        case "tertiarySystemBackgroundColor": return dynamic(light: .white, dark: srgb(44, 44, 46))
        case "systemGroupedBackgroundColor": return dynamic(light: srgb(242, 242, 247), dark: .black)
        case "secondarySystemGroupedBackgroundColor": return dynamic(light: .white, dark: srgb(28, 28, 30))
        case "tertiarySystemGroupedBackgroundColor": return dynamic(light: srgb(242, 242, 247), dark: srgb(44, 44, 46))
        case "systemFillColor": return dynamic(light: srgb(120, 120, 128, 0.20), dark: srgb(120, 120, 128, 0.36))
        case "secondarySystemFillColor": return dynamic(light: srgb(120, 120, 128, 0.16), dark: srgb(120, 120, 128, 0.32))
        case "tertiarySystemFillColor": return dynamic(light: srgb(118, 118, 128, 0.12), dark: srgb(118, 118, 128, 0.24))
        case "quaternarySystemFillColor": return dynamic(light: srgb(116, 116, 128, 0.08), dark: srgb(118, 118, 128, 0.18))
        case "systemGray2Color": return dynamic(light: srgb(174, 174, 178), dark: srgb(99, 99, 102))
        case "systemGray3Color": return dynamic(light: srgb(199, 199, 204), dark: srgb(72, 72, 74))
        case "systemGray4Color": return dynamic(light: srgb(209, 209, 214), dark: srgb(58, 58, 60))
        case "systemGray5Color": return dynamic(light: srgb(229, 229, 234), dark: srgb(44, 44, 46))
        case "systemGray6Color": return dynamic(light: srgb(242, 242, 247), dark: srgb(28, 28, 30))
        case "lightTextColor": return UIColor(white: 1, alpha: 0.6)
        case "darkTextColor": return .black
        default: return nil
        }
    }
    #endif
    #endif

    #if os(macOS)
    private static func appKit(_ name: String) -> NSColor? {
        switch name {
        case "systemRedColor": .systemRed
        case "systemOrangeColor": .systemOrange
        case "systemYellowColor": .systemYellow
        case "systemGreenColor": .systemGreen
        case "systemMintColor": .systemMint
        case "systemTealColor": .systemTeal
        case "systemCyanColor": .systemCyan
        case "systemBlueColor": .systemBlue
        case "systemIndigoColor": .systemIndigo
        case "systemPurpleColor": .systemPurple
        case "systemPinkColor": .systemPink
        case "systemBrownColor": .systemBrown
        case "systemGrayColor": .systemGray
        case "labelColor": .labelColor
        case "secondaryLabelColor": .secondaryLabelColor
        case "tertiaryLabelColor": .tertiaryLabelColor
        case "quaternaryLabelColor": .quaternaryLabelColor
        // The macOS 26.5 SDK requires this Swift spelling; macOS 27 SDKs retain it as an alias.
        case "quinaryLabelColor": .quinaryLabel
        case "linkColor": .linkColor
        case "placeholderTextColor": .placeholderTextColor
        case "windowFrameTextColor": .windowFrameTextColor
        case "selectedMenuItemTextColor": .selectedMenuItemTextColor
        case "alternateSelectedControlTextColor": .alternateSelectedControlTextColor
        case "headerTextColor": .headerTextColor
        case "separatorColor": .separatorColor
        case "gridColor": .gridColor
        case "windowBackgroundColor": .windowBackgroundColor
        case "underPageBackgroundColor": .underPageBackgroundColor
        case "controlBackgroundColor": .controlBackgroundColor
        case "selectedContentBackgroundColor": .selectedContentBackgroundColor
        case "unemphasizedSelectedContentBackgroundColor": .unemphasizedSelectedContentBackgroundColor
        case "findHighlightColor": .findHighlightColor
        case "textColor": .textColor
        case "textBackgroundColor": .textBackgroundColor
        case "textInsertionPointColor": .textInsertionPointColor
        case "selectedTextColor": .selectedTextColor
        case "selectedTextBackgroundColor": .selectedTextBackgroundColor
        case "unemphasizedSelectedTextBackgroundColor": .unemphasizedSelectedTextBackgroundColor
        case "unemphasizedSelectedTextColor": .unemphasizedSelectedTextColor
        case "controlColor": .controlColor
        case "controlTextColor": .controlTextColor
        case "selectedControlColor": .selectedControlColor
        case "selectedControlTextColor": .selectedControlTextColor
        case "disabledControlTextColor": .disabledControlTextColor
        case "keyboardFocusIndicatorColor": .keyboardFocusIndicatorColor
        case "scrubberTexturedBackgroundColor": .scrubberTexturedBackground
        case "systemFillColor": .systemFill
        case "secondarySystemFillColor": .secondarySystemFill
        case "tertiarySystemFillColor": .tertiarySystemFill
        case "quaternarySystemFillColor": .quaternarySystemFill
        case "quinarySystemFillColor": .quinarySystemFill
        case "controlAccentColor": .controlAccentColor
        case "highlightColor": .highlightColor
        case "shadowColor": .shadowColor
        default: nil
        }
    }
    #endif
}
