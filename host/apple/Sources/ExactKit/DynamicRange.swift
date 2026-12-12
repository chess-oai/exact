// @ref LLP 1100 D8, D9 — what a display can show and what a node allows.
// Exact asks a layer for a dynamic range and tags what it hands Core
// Animation; it never tone-maps itself.
import QuartzCore
#if canImport(UIKit)
import UIKit
package typealias PlatformView = UIView
#else
import AppKit
package typealias PlatformView = NSView
#endif

package enum DisplayRange {
    /// The agent's pinned display headroom (`prefer dynamic-range`); `nil`
    /// reads the live display. Under the agent it starts SDR (LLP 1069.007 D2).
    nonisolated(unsafe) static var pinned: Double? = ExactEnv.agentMode ? 1 : nil

    /// The display's potential headroom over SDR white, not its current one.
    package static func headroom(_ view: PlatformView) -> Double {
        if let pinned { return pinned }
        #if canImport(UIKit)
        return Double((view.window?.screen ?? UIScreen.main).potentialEDRHeadroom)
        #else
        return Double((view.window?.screen ?? NSScreen.main)?.maximumPotentialExtendedDynamicRangeColorComponentValue ?? 1)
        #endif
    }

    /// Whether a node's HDR picture decodes as HDR. HDR suppression by the OS
    /// is ignored: it is transient, and the OS already limits the layer.
    package static func showsHDR(_ view: PlatformView, limit: String?) -> Bool {
        limit != "standard" && headroom(view) > 1
    }
}

/// A colour's exposure over SDR white, as UIKit's `linearExposure` /
/// `contentHeadroom` model it (LLP 1100 D2, D8). A colour in an extended or
/// PQ/HLG space is tagged with its own peak, so an untagged PQ white doesn't
/// draw at Core Graphics' implied 1000 nits.
package enum ColorRange {
    private static let extendedLinear2020 = CGColorSpace(name: CGColorSpace.extendedLinearITUR_2020)

    /// A colour's peak over SDR white, at least 1; 0 for a standard space.
    static func headroom(_ color: CGColor?) -> Float {
        guard let color, let space = color.colorSpace,
              CGColorSpaceUsesExtendedRange(space) || CGColorSpaceUsesITUR_2100TF(space) else { return 0 }
        // Standard sRGB and gray values in [0, 1] lie within Rec. 2020 SDR white.
        if let name = space.name, (name == CGColorSpace.extendedSRGB || name == CGColorSpace.extendedGray),
           let c = color.components, c.count >= 2 {
            var inUnit = true
            for i in 0..<(c.count - 1) where c[i] < 0 || c[i] > 1 { inUnit = false; break }
            if inUnit { return 1 }
        }
        // Measured in linear Rec. 2020, not read off the colour: Core Graphics
        // answers 1000 nits for any untagged PQ/HLG colour.
        guard let linear = extendedLinear2020,
              let c = color.converted(to: linear, intent: .relativeColorimetric, options: nil)?.components, c.count == 4
        else { return 1 }
        return max(1, Float(max(c[0], c[1], c[2])))
    }

    /// Extended components can encode SDR colors outside the storage gamut.
    static func needsExtendedComponents(_ color: CGColor?) -> Bool {
        guard let color, let space = color.colorSpace, space.model == .rgb,
              CGColorSpaceUsesExtendedRange(space) || CGColorSpaceUsesITUR_2100TF(space),
              let c = color.components else { return false }
        return c.prefix(3).contains { $0 < 0 || $0 > 1 }
    }

    static func isHDR(_ color: CGColor?) -> Bool { headroom(color) > 1 }

    /// The colour tagged with its headroom (`CGColor(headroom:)`), components unchanged.
    package static func tagged(_ color: CGColor) -> CGColor {
        guard #available(iOS 26, macOS 26, tvOS 26, *), let space = color.colorSpace, space.model == .rgb,
              let c = color.components, c.count == 4, case let h = headroom(color), h >= 1,
              let tagged = CGColor(headroom: h, colorSpace: space, red: c[0], green: c[1], blue: c[2], alpha: c[3]) else { return color }
        return tagged
    }
}

/// `dynamic-range-limit` as a layer's range.
@available(iOS 26, macOS 26, tvOS 26, *)
package func layerRange(_ limit: String?) -> CALayer.DynamicRange {
    limit == "standard" ? .standard : limit == "constrained" ? .constrainedHigh : .high
}

extension CALayer {
    private func setColorRange(hdr: Bool, limit: String?) {
        if #available(iOS 26, macOS 26, tvOS 26, *) {
            let range: CALayer.DynamicRange = hdr ? layerRange(limit) : .standard
            if preferredDynamicRange != range { preferredDynamicRange = range }
        } else {
            #if !os(tvOS)
            let wants = hdr && limit != "standard"
            if wantsExtendedDynamicRangeContent != wants { wantsExtendedDynamicRangeContent = wants }
            #endif
        }
    }

    @inline(__always)
    private static func colorHasExtended(_ c: CGColor?) -> Bool {
        guard let c, let space = c.colorSpace,
              CGColorSpaceUsesExtendedRange(space) || CGColorSpaceUsesITUR_2100TF(space) else { return false }
        return ColorRange.isHDR(c) || ColorRange.needsExtendedComponents(c)
    }

    private func hasExtendedOwnColor() -> Bool {
        if Self.colorHasExtended(backgroundColor) { return true }
        if borderWidth > 0, Self.colorHasExtended(borderColor) { return true }
        if shadowOpacity > 0, Self.colorHasExtended(shadowColor) { return true }
        if let shape = self as? CAShapeLayer {
            if Self.colorHasExtended(shape.fillColor) || Self.colorHasExtended(shape.strokeColor) { return true }
        }
        if let gradient = self as? CAGradientLayer, let colors = gradient.colors as? [CGColor] {
            for c in colors where Self.colorHasExtended(c) { return true }
        }
        return false
    }

    private func hasHDROwnColor() -> Bool {
        if ColorRange.isHDR(backgroundColor) { return true }
        if borderWidth > 0, ColorRange.isHDR(borderColor) { return true }
        if shadowOpacity > 0, ColorRange.isHDR(shadowColor) { return true }
        if let shape = self as? CAShapeLayer {
            if ColorRange.isHDR(shape.fillColor) || ColorRange.isHDR(shape.strokeColor) { return true }
        }
        if let gradient = self as? CAGradientLayer, let colors = gradient.colors as? [CGColor] {
            for c in colors where ColorRange.isHDR(c) { return true }
        }
        return false
    }

    /// An HDR colour this layer paints asks for what `limit` allows; `deep`
    /// does the same for every sublayer (a shadow caster, an SVG scene).
    package func applyColorRange(limit: String?, deep: Bool = false) {
        setColorRange(hdr: hasExtendedOwnColor(), limit: limit)
        if self is CAGradientLayer { mapsExtendedRange(hasHDROwnColor()) }
        if deep { sublayers?.forEach { $0.applyColorRange(limit: limit, deep: true) } }
    }

    /// Core Animation maps extended-range contents to the layer's range only
    /// under `ifSupported`.
    private func mapsExtendedRange(_ hdr: Bool) {
        guard #available(iOS 18, macOS 15, tvOS 18, *) else { return }
        let mode: CALayer.ToneMapMode = hdr ? .ifSupported : .automatic
        if toneMapMode != mode { toneMapMode = mode }
    }

    /// Ask for a half-float backing store for HDR drawing. `contentsFormat`
    /// is a hint: only an actual format change needs the view to draw again.
    func applyDrawnRange(headroom h: Float, extended: Bool = false, limit: String?) -> Bool {
        let hdr = h > 1 || extended
        let format: CALayerContentsFormat = hdr ? .RGBA16Float : .RGBA8Uint
        let previous = contentsFormat
        // Only a store this made half float goes back to eight bits.
        let requested = previous != format && (hdr || previous == .RGBA16Float)
        if requested { contentsFormat = format }
        if hdr {
            applyDynamicRange(hdr: true, headroom: max(1, h), limit: limit)
        } else {
            if #available(iOS 26, macOS 26, tvOS 26, *), contentsHeadroom != 0 { contentsHeadroom = 0 }
            applyColorRange(limit: limit)
        }
        return contentsFormat != previous
    }

    /// Where a text raster's headroom is kept, so a later limit can re-ask.
    static let textHeadroomKey = "exactTextHeadroom"

    /// A text raster's layer, and the layer of its HDR `text-shadow` under it.
    func applyTextRange(headroom: Float? = nil, limit: String?, skipZeroKVC: Bool = false) {
        let ink: Float
        if let headroom {
            if headroom > 0 {
                setValue(NSNumber(value: headroom), forKey: Self.textHeadroomKey)
            } else if !skipZeroKVC {
                setValue(nil, forKey: Self.textHeadroomKey)
            }
            ink = headroom
        } else if skipZeroKVC {
            ink = 0
        } else {
            ink = (value(forKey: Self.textHeadroomKey) as? NSNumber)?.floatValue ?? 0
        }
        let h = max(ink, shadowOpacity > 0 ? ColorRange.headroom(shadowColor) : 0)
        let extended = ink >= 1 || (shadowOpacity > 0 && ColorRange.needsExtendedComponents(shadowColor))
        applyDynamicRange(hdr: h > 1 || extended, headroom: max(1, h), limit: limit)
        mapsExtendedRange(ink > 1)
        textCast?.applyTextRange(limit: limit)
    }

    /// An HDR bitmap's layer asks for what `limit` allows, with its headroom.
    /// Anything else stays standard: an EDR layer costs the compositor even
    /// when its content is SDR.
    package func applyDynamicRange(hdr: Bool, headroom: Float, limit: String?) {
        if #available(iOS 26, macOS 26, tvOS 26, *) {
            let range: CALayer.DynamicRange = hdr ? layerRange(limit) : .standard
            if preferredDynamicRange != range { preferredDynamicRange = range }
            let tag = CGFloat(hdr ? headroom : 0)
            if contentsHeadroom != tag { contentsHeadroom = tag }
        } else {
            // No "constrained" before 26: it draws as `no-limit`.
            #if !os(tvOS)
            let wants = hdr && limit != "standard"
            if wantsExtendedDynamicRangeContent != wants { wantsExtendedDynamicRangeContent = wants }
            #endif
        }
    }

    /// What the agent reports of a layer's range (LLP 1100 D12).
    package var dynamicRangeFacts: [String: Any] {
        if #available(iOS 26, macOS 26, tvOS 26, *) {
            let names: [CALayer.DynamicRange: String] = [.standard: "standard", .constrainedHigh: "constrained", .high: "high", .automatic: "automatic"]
            return ["dynamicRange": names[preferredDynamicRange] ?? "\(preferredDynamicRange)", "contentsHeadroom": contentsHeadroom]
        }
        #if os(tvOS)
        return ["dynamicRange": "standard"]
        #else
        return ["dynamicRange": wantsExtendedDynamicRangeContent ? "high" : "standard"]
        #endif
    }
}

extension NodeView {
    /// UIKit puts fitted bitmaps inside a clipping layer; flights and AppKit
    /// use the image layer itself.
    package var imageContentLayer: CALayer? {
        #if os(iOS) || os(tvOS)
        return imageLayer?.contents != nil ? imageLayer : imageLayer?.sublayers?.first
        #else
        return imageLayer
        #endif
    }

    /// A changed `dynamic-range-limit` re-asks this node's layers and re-plans
    /// its HDR picture if the decode no longer matches.
    func syncDynamicRange(from old: NodeStyle) {
        guard old["dynamic_range_limit"] != style["dynamic_range_limit"] else { return }
        applyColorRanges()
        guard kind == "image" else { return }
        presenter?.session?.rasters?.rangeChanged(self)
        if let bitmap = raster?.image {
            #if os(iOS) || os(tvOS)
            applyImageRange(bitmap, limit: style["dynamic_range_limit"]?.string)
            #else
            imageContentLayer?.applyDynamicRange(hdr: bitmap.isHDR, headroom: bitmap.headroom, limit: style["dynamic_range_limit"]?.string)
            #endif
        }
    }

    /// Every layer this node paints an HDR colour on asks for what its
    /// `dynamic-range-limit` allows. An untagged colour past white would draw
    /// at whatever headroom other layers raised the display to.
    func applyColorRanges(drawing: Bool = false) {
        let limit = style["dynamic_range_limit"]?.string
        #if os(macOS)
        // Plain SDR views need no CALayer ObjC range reads on every draw.
        if drawing, !hadHDRColorRange, limit == nil, !hasBoxPaint, shadowCaster == nil, insetCaster == nil,
           !hasSvgScene, textRasterOverflowLayer == nil, boxExtension == nil, textRaster == nil,
           (!isParagraph || paragraphHeadroom(drawing: true) <= 1) {
            return
        }
        #endif
        #if os(iOS) || os(tvOS)
        let own: CALayer? = layer
        let ink = textRasterLayer
        #else
        let own = layer
        let ink = textRasterOverflowLayer
        #endif
        let (headroom, extended) = drawnRange(drawing: drawing)
        #if os(macOS)
        hadHDRColorRange = headroom > 1 || extended || limit != nil
        #endif
        if own?.applyDrawnRange(headroom: headroom, extended: extended, limit: limit) == true {
            #if os(iOS) || os(tvOS)
            setNeedsDisplay()
            #else
            needsDisplay = true
            #endif
        }
        boxBorder?.applyColorRange(limit: limit)
        boxFill?.applyColorRange(limit: limit)
        boxGradient?.applyColorRange(limit: limit)
        if let ext = boxExtension {
            #if os(iOS) || os(tvOS)
            ext.picture?.layer.applyColorRange(limit: limit)
            #else
            ext.picture?.layer?.applyColorRange(limit: limit)
            #endif
            (ext.view as? ExtensionStrip)?.strip.applyColorRange(limit: limit)
        }
        shadowCaster?.applyColorRange(limit: limit, deep: true)
        insetCaster?.applyColorRange(limit: limit, deep: true)
        #if os(iOS) || os(tvOS)
        ink?.applyTextRange(limit: limit, skipZeroKVC: specs?.hasStoredTextHeadroom != true)
        #else
        ink?.applyTextRange(limit: limit)
        #endif
        #if os(macOS)
        if textRaster != nil && textRasterOverflowLayer == nil { own?.applyTextRange(limit: limit) }
        #endif
        if hasSvgScene {
            for l in own?.sublayers ?? [] where l.name == SvgLink.rootName { l.applyColorRange(limit: limit, deep: true) }
        }
    }

    private static let drawnColorKeys = ["background_color", "border_color_top", "border_color_right", "border_color_bottom", "border_color_left"]

    /// Whether any style or inline run on this paragraph can carry wide-gamut
    /// or HDR channels (`Spec.headroom`), avoiding `paragraphSpec()` for plain
    /// SDR text when AppKit queries `wantsUpdateLayer`.
    private var mayHaveTextHeadroom: Bool {
        if style["text_color"]?.isWideColor == true { return true }
        if style["text_shadow"] != nil || style["text_stroke_color"] != nil { return true }
        if props["markup"] == "markdown" { return true }
        return !inlineText.isEmpty
    }

    func paragraphHeadroom(drawing: Bool) -> Float {
        if let h = cachedTextHeadroom { return h }
        guard mayHaveTextHeadroom else {
            #if os(macOS)
            cachedTextHeadroom = 0
            #endif
            return 0
        }
        // Outside a draw only an already-made spec counts, so a paragraph's spec stays lazy.
        guard let spec = drawing ? paragraphSpec() : cachedTextSpec else { return 0 }
        let h = spec.headroom
        cachedTextHeadroom = h
        return h
    }

    /// The peak and extended-component need of what this view draws itself
    /// (a drawn box, a paragraph drawn rather than rastered) in a single pass.
    private func drawnRange(drawing: Bool) -> (headroom: Float, extended: Bool) {
        #if os(iOS) || os(tvOS)
        let (box, text) = (boxDrawn, isParagraph && textRaster == nil)
        #else
        let (box, text) = (boxNeedsDraw, isParagraph && !rastersText)
        #endif
        var h: Float = 0
        var extended = false
        if box {
            if let bgImage = style["background_image"] {
                let dark = drawsDark
                for gradient in GradientLink.layers(bgImage, tint: gradientTint) {
                    for c in gradient.stops(dark: dark).1 {
                        h = max(h, ColorRange.headroom(c))
                        if !extended && ColorRange.needsExtendedComponents(c) { extended = true }
                    }
                }
            }
            for key in Self.drawnColorKeys {
                if let val = style[key], val.isWideColor, let c = cgColor(key) {
                    h = max(h, ColorRange.headroom(c))
                    if !extended && ColorRange.needsExtendedComponents(c) { extended = true }
                }
            }
        }
        if text { h = max(h, paragraphHeadroom(drawing: drawing)) }
        return (h, extended)
    }

    /// The peak of what this view draws itself (a drawn box, a paragraph
    /// drawn rather than rastered), or 0.
    func drawnHeadroom(drawing: Bool) -> Float { drawnRange(drawing: drawing).headroom }

    /// Before a paragraph draws: its backing store in the format its colours need.
    func syncDrawnRange() {
        guard isParagraph else { return }
        applyColorRanges(drawing: true)
    }
}

extension Spec {
    /// The paragraph's `text-shadow` if it is past SDR white. The raster
    /// paints it apart, as it does a run's own (`TextRasterJob.render`).
    var hdrShadow: [Double]? { shadow.flatMap { ColorRange.isHDR(TextEngine.shadowColor($0)) ? $0 : nil } }

    /// The peak over SDR white of the paragraph's colours.
    var headroom: Float {
        var colors: [[Double]?] = [color, shadow.map { Array($0[3...]) }]
        for r in runs {
            colors += [r.color, r.background, r.shadow.map { Array($0[3...]) }, r.stroke.map { Array($0[1...]) }]
        }
        return colors.reduce(Float(0)) { h, c in
            guard let c, c.count == 9 else { return h }
            return max(h, ColorRange.headroom(TextEngine.color(c).cgColor))
        }
    }
}
