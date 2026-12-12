// @exact/maps on Apple (LLP 1133.021 D1-D5, §12; amended 2026-12-07): `exact-map` is an
// `MKMapView`, its pins MapKit's `MKMarkerAnnotationView`s, its badged markers reusable
// native pill `MKAnnotationView` subviews reacting live to Dark Mode and Dynamic Type, and
// its image markers reusable `MKAnnotationView` subviews decoded from `context.asset(_:)`.
//
// - The camera is a centre and a Web Mercator zoom (D1): MapKit's world is
//   `MKMapSize.world.width` (2^28) map points wide, which is 256 × 2^20, so
//   at zoom z one point spans 2^(20 - z) map points.
// - A camera prop moves the map only when its value changes, and only that
//   prop: a new `zoom` zooms about the centre the map shows now (D1).
// - `moveend` is `mapView(_:regionDidChangeAnimated:)`, whoever moved the
//   map; `change` is a selection the person made, never one a prop asked for.
// - Under the agent (unless bound with `--bind maps`) the map's content is
//   replaced by plain tiles, an `MKTileOverlay` that `canReplaceMapContent`
//   (§12), so a screenshot is stable and offline; the markers stay native.
// - Each marker is a part named by its id (§9 item 3): the map answers
//   `exactPartIds` with those ids and `exactPart:` with the marker's
//   annotation view, where a drive's real input lands.
// - Authored `apple.mapType` and `apple.emphasisStyle` set `preferredConfiguration`
//   before the first hatch call and restore the prior configuration when cleared.
// - The hatch (D5) is given the `MKMapView` after it is made and after each
//   props change; the module owns its delegate, the annotations it added, and
//   `preferredConfiguration` while either style word is authored.
import ExactPackage
import Foundation
import ImageIO
import MapKit
#if os(macOS)
import AppKit
#else
import UIKit
#endif

public final class MapsModule: NSObject, ExactPackage {
    /// The app's access hatch (D5): the map, after it is made and after each
    /// props change.
    public static var hatch: ((MKMapView) -> Void)?

    let context: ExactPackageContext
    private var maps: [String: MapView] = [:]
    var liveMapCount: Int { maps.count }

    public init(context: ExactPackageContext) {
        self.context = context
        super.init()
    }

    public func later(_ name: String, _ args: [String: Any], preferred: Any?, reply: @escaping ([String: Any]) -> Void) {
        reply(["error": "NotSupportedError"])
    }

    public func view(_ tag: String, id: String, props: [String: String], events: ExactPackageEvents) throws -> ExactPackageView {
        guard tag == "exact-map" else { throw ExactPackageRefusal("no view \(tag)") }
        let style = try MapStyle.parse(props)
        let map = MapView(
            id: id,
            plain: context.agent,
            style: style,
            events: events,
            asset: context.asset,
            log: context.log,
            onDestroy: { [weak self] view in self?.removeView(id: id, view) }
        )
        do {
            try map.setProps(props)
        } catch {
            map.destroy()
            throw error
        }
        maps[id] = map
        events.load()
        return map
    }

    private func removeView(id: String, _ view: MapView) {
        if maps[id] === view {
            maps.removeValue(forKey: id)
        }
    }

    public func destroy(_ done: @escaping () -> Void) {
        maps = [:]
        done()
    }
}

// MARK: CSS color and badge data model

struct RGBA: Equatable {
    let r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat

    var luminance: CGFloat {
        func lin(_ c: CGFloat) -> CGFloat { c <= 0.03928 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4) }
        return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    var cgColor: CGColor { CGColor(srgbRed: r, green: g, blue: b, alpha: a) }
    #if os(macOS)
    var platformColor: NSColor { NSColor(srgbRed: r, green: g, blue: b, alpha: a) }
    #else
    var platformColor: UIColor { UIColor(red: r, green: g, blue: b, alpha: a) }
    #endif
}

struct SchemeColor: Equatable {
    let light: RGBA
    let dark: RGBA

    func resolved(dark isDark: Bool) -> RGBA { isDark ? dark : light }

    static func parse(_ raw: String?) -> SchemeColor? {
        guard let raw else { return nil }
        let s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !s.isEmpty else { return nil }
        if s.lowercased().hasPrefix("light-dark("), s.hasSuffix(")") {
            let inner = String(s.dropFirst("light-dark(".count).dropLast())
            var depth = 0
            var split: String.Index?
            for idx in inner.indices {
                let c = inner[idx]
                if c == "(" { depth += 1 }
                else if c == ")" { depth -= 1 }
                else if c == ",", depth == 0 {
                    if split != nil { return nil }
                    split = idx
                }
            }
            guard let split, depth == 0 else { return nil }
            let lhs = String(inner[..<split])
            let rhs = String(inner[inner.index(after: split)...])
            guard let l = parseAtomic(lhs), let d = parseAtomic(rhs) else { return nil }
            return SchemeColor(light: l, dark: d)
        }
        guard let single = parseAtomic(s) else { return nil }
        return SchemeColor(light: single, dark: single)
    }

    private static func parseAtomic(_ raw: String) -> RGBA? {
        let s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if s.hasPrefix("#") {
            let hex = String(s.dropFirst())
            let chars = Array(hex)
            func byte(_ hi: Character, _ lo: Character) -> CGFloat? {
                guard let v = UInt8(String([hi, lo]), radix: 16) else { return nil }
                return CGFloat(v) / 255.0
            }
            switch chars.count {
            case 3:
                guard let r = byte(chars[0], chars[0]), let g = byte(chars[1], chars[1]), let b = byte(chars[2], chars[2]) else { return nil }
                return RGBA(r: r, g: g, b: b, a: 1)
            case 4:
                guard let r = byte(chars[0], chars[0]), let g = byte(chars[1], chars[1]), let b = byte(chars[2], chars[2]), let a = byte(chars[3], chars[3]) else { return nil }
                return RGBA(r: r, g: g, b: b, a: a)
            case 6:
                guard let r = byte(chars[0], chars[1]), let g = byte(chars[2], chars[3]), let b = byte(chars[4], chars[5]) else { return nil }
                return RGBA(r: r, g: g, b: b, a: 1)
            case 8:
                guard let r = byte(chars[0], chars[1]), let g = byte(chars[2], chars[3]), let b = byte(chars[4], chars[5]), let a = byte(chars[6], chars[7]) else { return nil }
                return RGBA(r: r, g: g, b: b, a: a)
            default:
                return nil
            }
        }
        let lower = s.lowercased()
        let prefix: String
        if lower.hasPrefix("rgba(") { prefix = "rgba(" }
        else if lower.hasPrefix("rgb(") { prefix = "rgb(" }
        else { return nil }
        guard s.hasSuffix(")") else { return nil }
        let body = String(s.dropFirst(prefix.count).dropLast())
            .replacingOccurrences(of: "/", with: " ")
            .replacingOccurrences(of: ",", with: " ")
        let parts = body.split { $0.isWhitespace }.map(String.init)
        guard parts.count == 3 || parts.count == 4,
              let r = Double(parts[0]), let g = Double(parts[1]), let b = Double(parts[2]),
              (0...255).contains(r), (0...255).contains(g), (0...255).contains(b) else { return nil }
        let a: Double
        if parts.count == 4 {
            let p = parts[3]
            if p.hasSuffix("%"), let v = Double(p.dropLast()) { a = v / 100.0 }
            else if let v = Double(p) { a = v }
            else { return nil }
            guard (0...1).contains(a) else { return nil }
        } else {
            a = 1
        }
        return RGBA(r: CGFloat(r / 255), g: CGFloat(g / 255), b: CGFloat(b / 255), a: CGFloat(a))
    }
}

struct BadgeColorsSpec: Equatable {
    let backgroundColor: SchemeColor?
    let color: SchemeColor?
    let borderColor: SchemeColor?
    var any: Bool { backgroundColor != nil || color != nil || borderColor != nil }
}

struct BadgeSpec: Equatable {
    let label: String
    let base: BadgeColorsSpec
    let selected: BadgeColorsSpec?
}

enum MarkerImageLimits {
    static let minSizePx: Double = 1
    static let maxSizePx: Double = 128
    static let defaultAnchorX: Double = 0.5
    static let defaultAnchorY: Double = 1.0
    static let selectedScale: CGFloat = 1.06
    static let maxCacheEntries = 64
    static let maxWarnings = 256
    static let maxSourceSide = 16_384
    static let maxDecodePixels = 4_194_304 // 16 MiB intermediate RGBA decode cap.
}

struct MarkerAnchorSpec: Equatable {
    let x: Double
    let y: Double

    init(x: Double, y: Double) {
        assert(x.isFinite && x >= 0 && x <= 1, "marker anchor x out of [0, 1]")
        assert(y.isFinite && y >= 0 && y <= 1, "marker anchor y out of [0, 1]")
        self.x = x
        self.y = y
    }

    static let defaultPin = MarkerAnchorSpec(x: MarkerImageLimits.defaultAnchorX, y: MarkerImageLimits.defaultAnchorY)
}

struct MarkerImageSpec: Equatable {
    let src: String
    let width: Double
    let height: Double
    let anchor: MarkerAnchorSpec
    let selected: String?

    init(src: String, width: Double, height: Double, anchor: MarkerAnchorSpec, selected: String?) {
        assert(!src.isEmpty)
        assert(width.isFinite && width >= MarkerImageLimits.minSizePx && width <= MarkerImageLimits.maxSizePx)
        assert(height.isFinite && height >= MarkerImageLimits.minSizePx && height <= MarkerImageLimits.maxSizePx)
        self.src = src
        self.width = width
        self.height = height
        self.anchor = anchor
        self.selected = selected
    }
}

struct ResolvedMarkerImage: Equatable {
    let spec: MarkerImageSpec
    let baseKey: MarkerImageCache.Key
    let base: CGImage
    let selectedKey: MarkerImageCache.Key?
    let selected: CGImage?

    init(
        spec: MarkerImageSpec,
        baseKey: MarkerImageCache.Key,
        base: CGImage,
        selectedKey: MarkerImageCache.Key? = nil,
        selected: CGImage? = nil
    ) {
        assert((selected != nil) == (selectedKey != nil), "selected image and key must match")
        self.spec = spec
        self.baseKey = baseKey
        self.base = base
        self.selectedKey = selectedKey
        self.selected = selected
    }

    static func == (lhs: ResolvedMarkerImage, rhs: ResolvedMarkerImage) -> Bool {
        lhs.spec == rhs.spec
            && lhs.baseKey == rhs.baseKey
            && lhs.base === rhs.base
            && lhs.selectedKey == rhs.selectedKey
            && lhs.selected === rhs.selected
    }
}

enum MarkerKind: Equatable { case pin, badge, image }

/// Bounded LRU cache of decoded marker `CGImage`s keyed by canonical asset path and target pixel dimensions.
final class MarkerImageCache {
    struct Key: Hashable {
        let path: String
        let targetWidth: Int
        let targetHeight: Int

        init(url: URL, targetWidth: Int, targetHeight: Int) {
            assert(targetWidth > 0 && targetHeight > 0)
            self.path = url.standardizedFileURL.path
            self.targetWidth = targetWidth
            self.targetHeight = targetHeight
        }
    }

    private let maxEntries: Int
    private var entries: [Key: CGImage] = [:]
    private var order: [Key] = []
    private(set) var decodeCount = 0

    init(maxEntries: Int = MarkerImageLimits.maxCacheEntries) {
        assert(maxEntries > 0)
        self.maxEntries = maxEntries
    }

    var count: Int { entries.count }

    /// EXIF orientations 5..8 apply a 90° or 270° rotation, swapping width and height.
    static func orientedDimensions(width: Int, height: Int, orientation: UInt32) -> (width: Int, height: Int) {
        (5...8).contains(orientation) ? (height, width) : (width, height)
    }

    /// Compute the thumbnail max-pixel bound that covers both target axes for the oriented source dimensions
    /// while staying within the intermediate decode pixel cap.
    static func thumbnailMaxPixel(orientedWidth: Int, orientedHeight: Int, targetWidth: Int, targetHeight: Int) -> Int? {
        assert(targetWidth > 0 && targetHeight > 0)
        guard orientedWidth > 0, orientedHeight > 0,
              orientedWidth <= MarkerImageLimits.maxSourceSide,
              orientedHeight <= MarkerImageLimits.maxSourceSide else { return nil }
        let scaleX = Double(targetWidth) / Double(orientedWidth)
        let scaleY = Double(targetHeight) / Double(orientedHeight)
        var scale = min(1.0, max(scaleX, scaleY))
        let totalPixels = Double(orientedWidth) * Double(orientedHeight)
        if totalPixels * scale * scale > Double(MarkerImageLimits.maxDecodePixels) {
            scale = min(scale, sqrt(Double(MarkerImageLimits.maxDecodePixels) / totalPixels))
        }
        return max(1, Int(ceil(Double(max(orientedWidth, orientedHeight)) * scale)))
    }

    func cached(for key: Key) -> CGImage? {
        guard let hit = entries[key] else { return nil }
        promote(key)
        return hit
    }

    func decode(url: URL, targetWidth: Int, targetHeight: Int) -> CGImage? {
        let key = Key(url: url, targetWidth: targetWidth, targetHeight: targetHeight)
        if let hit = cached(for: key) { return hit }
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
              let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let pw = props[kCGImagePropertyPixelWidth] as? Int,
              let ph = props[kCGImagePropertyPixelHeight] as? Int else { return nil }
        let tiff = props[kCGImagePropertyTIFFDictionary] as? [CFString: Any]
        let orientation = (props[kCGImagePropertyOrientation] as? NSNumber)?.uint32Value
            ?? (tiff?[kCGImagePropertyTIFFOrientation] as? NSNumber)?.uint32Value
            ?? 1
        let oriented = Self.orientedDimensions(width: pw, height: ph, orientation: orientation)
        guard let thumbMax = Self.thumbnailMaxPixel(
            orientedWidth: oriented.width,
            orientedHeight: oriented.height,
            targetWidth: targetWidth,
            targetHeight: targetHeight
        ) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: thumbMax,
        ]
        guard let decoded = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
        let outW = min(decoded.width, targetWidth)
        let outH = min(decoded.height, targetHeight)
        let image: CGImage
        if decoded.width == outW && decoded.height == outH {
            image = decoded
        } else if let resized = Self.resize(decoded, width: outW, height: outH) {
            image = resized
        } else {
            return nil
        }
        decodeCount += 1
        if entries.count >= maxEntries, let evicted = order.first {
            order.removeFirst()
            entries.removeValue(forKey: evicted)
        }
        entries[key] = image
        order.append(key)
        assert(entries.count <= maxEntries && entries.count == order.count)
        return image
    }

    private static func resize(_ image: CGImage, width: Int, height: Int) -> CGImage? {
        assert(width > 0 && height > 0)
        let space = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
        let info = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
        guard let ctx = CGContext(
            data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
            space: space, bitmapInfo: info
        ) else { return nil }
        ctx.interpolationQuality = .high
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return ctx.makeImage()
    }

    func clear() {
        entries.removeAll()
        order.removeAll()
    }

    private func promote(_ key: Key) {
        if let idx = order.firstIndex(of: key) {
            order.remove(at: idx)
            order.append(key)
        }
    }
}

struct MarkerSpec: Equatable {
    let id: String
    let latitude: Double
    let longitude: Double
    let title: String?
    let badge: BadgeSpec?
    let image: ResolvedMarkerImage?
    let imageAuthored: Bool
    let zIndex: Int

    var kind: MarkerKind {
        if image != nil { return .image }
        if !imageAuthored && badge != nil { return .badge }
        return .pin
    }

    var accessibleName: String {
        let t = title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let b = imageAuthored ? "" : (badge?.label ?? "")
        if !t.isEmpty && !b.isEmpty {
            return t.caseInsensitiveCompare(b) == .orderedSame ? t : "\(t), \(b)"
        }
        if !t.isEmpty { return t }
        if !b.isEmpty { return b }
        return id
    }
}

func mapZPriority(_ zIndex: Int) -> MKAnnotationViewZPriority {
    let clamped = max(-499, min(499, zIndex))
    return MKAnnotationViewZPriority(Float(500 + clamped))
}

/// A marker the app gave: its id, the part's name.
final class Marker: MKPointAnnotation {
    let id: String
    var badge: BadgeSpec?
    var image: ResolvedMarkerImage?
    var imageAuthored: Bool
    var zIndex: Int

    init(spec: MarkerSpec) {
        self.id = spec.id
        self.badge = spec.badge
        self.image = spec.image
        self.imageAuthored = spec.imageAuthored
        self.zIndex = spec.zIndex
        super.init()
        self.title = spec.title
        self.coordinate = CLLocationCoordinate2D(latitude: spec.latitude, longitude: spec.longitude)
    }

    var kind: MarkerKind {
        if image != nil { return .image }
        if !imageAuthored && badge != nil { return .badge }
        return .pin
    }

    var accessibleName: String {
        MarkerSpec(
            id: id,
            latitude: coordinate.latitude,
            longitude: coordinate.longitude,
            title: title,
            badge: badge,
            image: image,
            imageAuthored: imageAuthored,
            zIndex: zIndex
        ).accessibleName
    }
}

// MARK: Live native pill annotation view (iOS, tvOS, macOS — public API only)

final class BadgeAnnotationView: MKAnnotationView {
    static let reuseId = "badge"
    private static let maxPillWidth: CGFloat = 180
    private static let minTouchSide: CGFloat = 44

    private var spec: BadgeSpec?
    private var markerZIndex: Int = 0

    #if os(macOS)
    private let pillView = NSView(frame: .zero)
    private let labelField = NSTextField(labelWithString: "")
    #else
    private let pillView = UIView(frame: .zero)
    private let labelView = UILabel(frame: .zero)
    #endif

    override init(annotation: MKAnnotation?, reuseIdentifier: String?) {
        super.init(annotation: annotation, reuseIdentifier: reuseIdentifier)
        setup()
    }

    @available(*, unavailable)
    required init?(coder aDecoder: NSCoder) { fatalError("init(coder:) unavailable") }

    private func setup() {
        canShowCallout = false
        centerOffset = .zero
        displayPriority = .required
        collisionMode = .rectangle
        selectedZPriority = .max

        #if os(macOS)
        wantsLayer = true
        pillView.wantsLayer = true
        pillView.layer?.masksToBounds = false
        labelField.lineBreakMode = .byTruncatingTail
        labelField.maximumNumberOfLines = 1
        labelField.alignment = .center
        labelField.font = NSFont.monospacedDigitSystemFont(ofSize: 13, weight: .semibold)
        pillView.addSubview(labelField)
        addSubview(pillView)
        #else
        isAccessibilityElement = true
        accessibilityTraits = .button
        pillView.isUserInteractionEnabled = false
        labelView.numberOfLines = 1
        labelView.lineBreakMode = .byTruncatingTail
        labelView.textAlignment = .center
        pillView.addSubview(labelView)
        addSubview(pillView)
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitPreferredContentSizeCategory.self]) { (self: Self, _) in
            self.applyAppearance()
        }
        #endif
    }

    func configure(marker: Marker) {
        self.annotation = marker
        self.spec = marker.badge
        self.markerZIndex = marker.zIndex
        self.zPriority = mapZPriority(marker.zIndex)
        self.selectedZPriority = .max
        #if os(macOS)
        setAccessibilityLabel(marker.accessibleName)
        #else
        accessibilityLabel = marker.accessibleName
        #endif
        applyAppearance()
    }

    override func setSelected(_ selected: Bool, animated: Bool) {
        super.setSelected(selected, animated: animated)
        applyAppearance()
    }

    #if os(macOS)
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyAppearance()
    }
    #else
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        let dx = min(0, (bounds.width - Self.minTouchSide) / 2)
        let dy = min(0, (bounds.height - Self.minTouchSide) / 2)
        return bounds.insetBy(dx: dx, dy: dy).contains(point)
    }
    #endif

    private func applyAppearance() {
        guard let spec else { return }
        #if os(macOS)
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        #else
        let isDark = traitCollection.userInterfaceStyle == .dark
        #endif

        let defaultRestBg = isDark ? RGBA(r: 0.122, g: 0.141, b: 0.173, a: 1) : RGBA(r: 1, g: 1, b: 1, a: 1)
        let defaultRestFg = isDark ? RGBA(r: 0.961, g: 0.969, b: 0.980, a: 1) : RGBA(r: 0.082, g: 0.090, b: 0.110, a: 1)
        let defaultRestBorder = isDark ? RGBA(r: 1, g: 1, b: 1, a: 0.22) : RGBA(r: 0, g: 0, b: 0, a: 0.14)
        let defaultSelBg = isDark ? RGBA(r: 1, g: 1, b: 1, a: 1) : RGBA(r: 0.082, g: 0.090, b: 0.110, a: 1)
        let defaultSelFg = isDark ? RGBA(r: 0.082, g: 0.090, b: 0.110, a: 1) : RGBA(r: 1, g: 1, b: 1, a: 1)
        let ringColor = isDark ? RGBA(r: 0.376, g: 0.647, b: 0.980, a: 1) : RGBA(r: 0.039, g: 0.400, b: 1.0, a: 1)

        func contrast(_ bg: RGBA) -> RGBA {
            bg.luminance > 0.36 ? RGBA(r: 0.082, g: 0.090, b: 0.110, a: 1) : RGBA(r: 1, g: 1, b: 1, a: 1)
        }

        let authored = spec.base.any
        let restBg = spec.base.backgroundColor?.resolved(dark: isDark) ?? defaultRestBg
        let restFg = spec.base.color?.resolved(dark: isDark) ?? (spec.base.backgroundColor != nil ? contrast(restBg) : defaultRestFg)
        let restBorder = spec.base.borderColor?.resolved(dark: isDark) ?? defaultRestBorder

        let bg: RGBA
        let fg: RGBA
        let border: RGBA
        let borderWidth: CGFloat
        if isSelected {
            let sel = spec.selected
            let hasExplicitSel = sel?.any ?? false
            if hasExplicitSel {
                bg = sel?.backgroundColor?.resolved(dark: isDark) ?? restBg
                fg = sel?.color?.resolved(dark: isDark) ?? (sel?.backgroundColor != nil ? contrast(bg) : restFg)
                border = sel?.borderColor?.resolved(dark: isDark) ?? restBorder
                borderWidth = 1
            } else if authored {
                bg = restBg
                fg = restFg
                border = ringColor
                borderWidth = 2
            } else {
                bg = defaultSelBg
                fg = defaultSelFg
                border = defaultSelBg
                borderWidth = 1
            }
        } else {
            bg = restBg
            fg = restFg
            border = restBorder
            borderWidth = 1
        }

        let padH: CGFloat = 10
        let padV: CGFloat = 4
        #if os(macOS)
        labelField.stringValue = spec.label
        labelField.textColor = fg.platformColor
        labelField.sizeToFit()
        let textW = min(ceil(labelField.frame.width), Self.maxPillWidth - padH * 2)
        let textH = ceil(labelField.frame.height)
        let pillW = max(28, textW + padH * 2)
        let pillH = max(28, textH + padV * 2)
        frame = CGRect(x: frame.origin.x, y: frame.origin.y, width: pillW, height: pillH)
        pillView.frame = bounds
        labelField.frame = CGRect(x: padH, y: floor((pillH - textH) / 2), width: pillW - padH * 2, height: textH)
        pillView.layer?.cornerRadius = pillH / 2
        pillView.layer?.backgroundColor = bg.cgColor
        pillView.layer?.borderColor = border.cgColor
        pillView.layer?.borderWidth = borderWidth
        pillView.layer?.shadowColor = CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 1)
        pillView.layer?.shadowOpacity = isSelected ? 0.34 : 0.22
        pillView.layer?.shadowRadius = isSelected ? 5 : 3
        pillView.layer?.shadowOffset = CGSize(width: 0, height: -1)
        #else
        let baseFont = UIFont.monospacedDigitSystemFont(ofSize: 13, weight: .semibold)
        let scaled = UIFontMetrics(forTextStyle: .footnote).scaledFont(for: baseFont, maximumPointSize: 20, compatibleWith: traitCollection)
        labelView.font = scaled
        labelView.text = spec.label
        labelView.textColor = fg.platformColor
        let measured = labelView.sizeThatFits(CGSize(width: Self.maxPillWidth - padH * 2, height: .greatestFiniteMagnitude))
        let textW = min(ceil(measured.width), Self.maxPillWidth - padH * 2)
        let textH = ceil(measured.height)
        let pillW = max(28, textW + padH * 2)
        let pillH = max(28, textH + padV * 2)
        bounds = CGRect(x: 0, y: 0, width: pillW, height: pillH)
        pillView.frame = bounds
        labelView.frame = CGRect(x: padH, y: floor((pillH - textH) / 2), width: pillW - padH * 2, height: textH)
        pillView.backgroundColor = bg.platformColor
        pillView.layer.cornerRadius = pillH / 2
        pillView.layer.borderColor = border.cgColor
        pillView.layer.borderWidth = borderWidth
        pillView.layer.shadowColor = UIColor.black.cgColor
        pillView.layer.shadowOpacity = isSelected ? 0.34 : 0.22
        pillView.layer.shadowRadius = isSelected ? 5 : 3
        pillView.layer.shadowOffset = CGSize(width: 0, height: 2)
        pillView.transform = isSelected ? CGAffineTransform(scaleX: 1.06, y: 1.06) : .identity
        accessibilityTraits = isSelected ? [.button, .selected] : .button
        #endif
    }
}

// MARK: Reusable image annotation view (iOS, tvOS, macOS — public API only)

final class ImageAnnotationView: MKAnnotationView {
    static let reuseId = "image"
    private static let minTouchSide: CGFloat = 44

    private var resolved: ResolvedMarkerImage?
    private var shownImage: CGImage?
    #if os(macOS)
    private final class PassiveImageView: NSImageView {
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
    private let imageView = PassiveImageView(frame: .zero)
    private var shownSize: CGSize = .zero
    #else
    private let imageView = UIImageView(frame: .zero)
    #endif

    var renderedImageFrame: CGRect { imageView.frame }
    var renderedCGImage: CGImage? { shownImage }

    /// Hit-testing rect in local coordinates covering both annotation bounds and the
    /// scaled image frame (expanded to a 44 pt minimum touch target on touch platforms).
    var hitBounds: CGRect {
        let visual = imageView.frame.isEmpty ? bounds : bounds.union(imageView.frame)
        #if os(macOS)
        return visual
        #else
        let dx = min(0, (visual.width - Self.minTouchSide) / 2)
        let dy = min(0, (visual.height - Self.minTouchSide) / 2)
        return visual.insetBy(dx: dx, dy: dy)
        #endif
    }

    override init(annotation: MKAnnotation?, reuseIdentifier: String?) {
        super.init(annotation: annotation, reuseIdentifier: reuseIdentifier)
        setup()
    }

    @available(*, unavailable)
    required init?(coder aDecoder: NSCoder) { fatalError("init(coder:) unavailable") }

    private func setup() {
        canShowCallout = false
        displayPriority = .required
        collisionMode = .rectangle
        selectedZPriority = .max
        #if os(macOS)
        wantsLayer = true
        layer?.masksToBounds = false
        imageView.wantsLayer = true
        imageView.imageScaling = .scaleAxesIndependently
        addSubview(imageView)
        #else
        clipsToBounds = false
        isAccessibilityElement = true
        accessibilityTraits = .button
        imageView.contentMode = .scaleToFill
        imageView.isUserInteractionEnabled = false
        addSubview(imageView)
        #endif
    }

    static func anchorCenterOffset(width: CGFloat, height: CGFloat, anchor: MarkerAnchorSpec) -> CGPoint {
        // MKAnnotationView is flipped on macOS and top-down on UIKit, so negative y moves the view up.
        CGPoint(x: (0.5 - CGFloat(anchor.x)) * width, y: (0.5 - CGFloat(anchor.y)) * height)
    }

    static func scaledImageFrame(width: CGFloat, height: CGFloat, anchor: MarkerAnchorSpec, scale: CGFloat, flippedY: Bool) -> CGRect {
        assert(scale > 0 && scale.isFinite)
        let sw = width * scale
        let sh = height * scale
        let x = -CGFloat(anchor.x) * (sw - width)
        let fy = flippedY ? CGFloat(anchor.y) : CGFloat(1.0 - anchor.y)
        let y = -fy * (sh - height)
        return CGRect(x: x, y: y, width: sw, height: sh)
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        resolved = nil
        shownImage = nil
        imageView.image = nil
        imageView.frame = .zero
        #if os(macOS)
        shownSize = .zero
        #endif
    }

    func configure(marker: Marker) {
        self.annotation = marker
        self.resolved = marker.image
        self.zPriority = mapZPriority(marker.zIndex)
        self.selectedZPriority = .max
        #if os(macOS)
        setAccessibilityLabel(marker.accessibleName)
        #else
        accessibilityLabel = marker.accessibleName
        #endif
        applyAppearance()
    }

    override func setSelected(_ selected: Bool, animated: Bool) {
        super.setSelected(selected, animated: animated)
        applyAppearance()
    }

    #if os(macOS)
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard !isHidden, alphaValue > 0 else { return nil }
        let local = superview != nil
            ? convert(point, from: superview)
            : NSPoint(x: point.x - frame.origin.x, y: point.y - frame.origin.y)
        return hitBounds.contains(local) ? self : nil
    }
    #else
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        hitBounds.contains(point)
    }
    #endif

    private func applyAppearance() {
        guard let resolved else { return }
        let w = CGFloat(resolved.spec.width)
        let h = CGFloat(resolved.spec.height)
        let useSelectedImage = isSelected && resolved.selected != nil
        let cg = useSelectedImage ? resolved.selected! : resolved.base
        let scale: CGFloat = (isSelected && !useSelectedImage) ? MarkerImageLimits.selectedScale : 1.0
        centerOffset = Self.anchorCenterOffset(width: w, height: h, anchor: resolved.spec.anchor)
        #if os(macOS)
        frame = CGRect(x: frame.origin.x, y: frame.origin.y, width: w, height: h)
        let targetFrame = Self.scaledImageFrame(width: w, height: h, anchor: resolved.spec.anchor, scale: scale, flippedY: isFlipped)
        imageView.frame = targetFrame
        if shownImage !== cg || shownSize != targetFrame.size {
            imageView.image = NSImage(cgImage: cg, size: targetFrame.size)
            shownImage = cg
            shownSize = targetFrame.size
        }
        #else
        bounds = CGRect(x: 0, y: 0, width: w, height: h)
        imageView.frame = Self.scaledImageFrame(width: w, height: h, anchor: resolved.spec.anchor, scale: scale, flippedY: true)
        if shownImage !== cg {
            imageView.image = UIImage(cgImage: cg)
            shownImage = cg
        }
        accessibilityTraits = isSelected ? [.button, .selected] : .button
        #endif
    }
}

enum MapStyle: Equatable {
    case none
    case standard(muted: Bool)
    case satellite
    case hybrid

    var isAuthored: Bool { self != .none }

    static func parse(_ props: [String: String]) throws -> MapStyle {
        enum MapType: String { case standard, satellite, hybrid, mutedStandard }
        enum Emphasis: String { case `default`, muted }
        let mapType: MapType? = try props["apple.mapType"].map { raw in
            guard let parsed = MapType(rawValue: raw) else {
                throw ExactPackageRefusal("invalid apple.mapType `\(raw)`: expected standard, satellite, hybrid, or mutedStandard")
            }
            return parsed
        }
        let emphasis: Emphasis? = try props["apple.emphasisStyle"].map { raw in
            guard let parsed = Emphasis(rawValue: raw) else {
                throw ExactPackageRefusal("invalid apple.emphasisStyle `\(raw)`: expected default or muted")
            }
            return parsed
        }
        switch mapType {
        case .satellite: return .satellite
        case .hybrid: return .hybrid
        case .standard: return .standard(muted: emphasis == .muted)
        case .mutedStandard: return .standard(muted: emphasis != .default)
        case nil: return emphasis.map { .standard(muted: $0 == .muted) } ?? .none
        }
    }

    func configuration() -> MKMapConfiguration? {
        switch self {
        case .none: return nil
        case .satellite: return MKImageryMapConfiguration()
        case .hybrid: return MKHybridMapConfiguration()
        case .standard(let muted):
            let config = MKStandardMapConfiguration()
            config.emphasisStyle = muted ? .muted : .default
            return config
        }
    }
}

/// The map view, answering a drive's parts.
final class PartedMap: MKMapView {
    var markers: () -> [Marker] = { [] }
    /// Told after each layout: a camera asked before the map had a size is placed then.
    var laidOut: () -> Void = {}
    #if os(macOS)
    override func layout() { super.layout(); laidOut() }
    #else
    override func layoutSubviews() { super.layoutSubviews(); laidOut() }
    #endif
    @objc func exactPartIds() -> [String] { markers().map(\.id) }
    /// The annotation view of marker `name` (§9 item 3), the view a
    /// drive's tap aims at; nil when it is not on screen.
    @objc func exactPart(_ name: String) -> AnyObject? {
        guard let marker = markers().first(where: { $0.id == name }) else { return nil }
        return view(for: marker)
    }
    static func annotationView(_ view: MKAnnotationView, containsWindowPoint point: CGPoint) -> Bool {
        let local = view.convert(point, from: nil)
        let rect = (view as? ImageAnnotationView)?.hitBounds ?? view.bounds
        return rect.contains(local)
    }

    /// The marker whose view holds `at`, a point in the window: sorted topmost-first
    /// (selected first, then descending `zIndex`) so overlapping taps hit the front marker.
    @objc func exactPartAt(_ at: NSValue) -> AnyObject? {
        #if os(macOS)
        let point = at.pointValue
        #else
        let point = at.cgPointValue
        #endif
        let selectedIds = Set(selectedAnnotations.compactMap { ($0 as? Marker)?.id })
        let ordered = markers().sorted { a, b in
            let sa = selectedIds.contains(a.id), sb = selectedIds.contains(b.id)
            if sa != sb { return sa }
            return a.zIndex > b.zIndex
        }
        let hit = ordered.first { marker in
            guard let v = view(for: marker), !v.isHidden else { return false }
            return Self.annotationView(v, containsWindowPoint: point)
        }
        return hit.map { $0.id as NSString }
    }
}

/// The camera's arithmetic, in plain numbers (screen points and map points).
///
/// MapKit fits a rect into what the map's layout margins leave, and centres it there; `centerCoordinate` is that same
/// centre. A rect the size of the whole map, fitted into the smaller area, comes out further away each time, so the
/// rect asked for here is the size of the area the margins leave: fitted, it is exactly the zoom.
enum MapCameraFit {
    struct Margins { var top = 0.0, left = 0.0, bottom = 0.0, right = 0.0 }
    struct Rect { var x: Double, y: Double, width: Double, height: Double }

    /// Map points per screen point at zoom `z`.
    static func scale(_ z: Double) -> Double { pow(2, 20 - z) }
    static func zoom(scale: Double) -> Double { 20 - log2(scale) }

    /// The area the margins leave in a map of this size; the whole map when they leave nothing.
    static func area(width: Double, height: Double, margins m: Margins) -> Rect {
        let w = width - m.left - m.right, h = height - m.top - m.bottom
        guard w > 0, h > 0 else { return Rect(x: 0, y: 0, width: width, height: height) }
        return Rect(x: m.left, y: m.top, width: w, height: h)
    }

    /// The rect that shows map point (`x`, `y`) in the middle of `area` at zoom `z`.
    static func target(x: Double, y: Double, zoom z: Double, area: Rect) -> Rect {
        let w = area.width * scale(z), h = area.height * scale(z)
        return Rect(x: x - w / 2, y: y - h / 2, width: w, height: h)
    }

    /// Whether a value is the one last reported, within half a step of the rounding and the float error about it.
    static func same(_ a: Double?, _ b: Double?, step: Double) -> Bool {
        guard let a, let b else { return false }
        return abs(a - b) <= step * 0.51
    }
}

final class MapView: NSObject, ExactPackageView, MKMapViewDelegate {
    private let map = PartedMap(frame: .zero)
    private let id: String
    private let events: ExactPackageEvents
    private let asset: (String) -> URL?
    private let log: (String) -> Void
    private var onDestroy: ((MapView) -> Void)?
    private var props: [String: String] = [:]
    private var currentSelected = ""
    private var warned: Set<String> = []
    let imageCache = MarkerImageCache()
    /// The camera props asked for and not yet laid out: a map with no size
    /// yet cannot place a zoom.
    private var pending: (CLLocationCoordinate2D?, Double?)?
    /// The camera the last `moveend` reported, until the map is moved from here. An app that keeps the camera in its
    /// state writes this back, and it is where the map already is.
    private var reported: (latitude: Double, longitude: Double, zoom: Double)?
    private var appliedStyle = MapStyle.none
    private var savedConfiguration: MKMapConfiguration?
    private var applying = false
    private var first = true

    init(
        id: String,
        plain: Bool,
        style: MapStyle,
        events: ExactPackageEvents,
        asset: @escaping (String) -> URL?,
        log: @escaping (String) -> Void,
        onDestroy: ((MapView) -> Void)? = nil
    ) {
        self.id = id; self.events = events; self.asset = asset; self.log = log; self.onDestroy = onDestroy
        super.init()
        map.delegate = self
        map.markers = { [weak self] in self?.markers ?? [] }
        map.laidOut = { [weak self] in
            guard let self, let (centre, zoom) = self.pending, self.map.bounds.width > 0 else { return }
            self.pending = nil
            self.move(centre, zoom, animated: false)
        }
        #if os(macOS)
        map.showsZoomControls = true
        #endif
        if plain {
            let tiles = PlainTiles()
            tiles.canReplaceMapContent = true
            map.addOverlay(tiles, level: .aboveLabels)
        }
        applyStyle(style)
        log("map \(id): \(plain ? "plain" : "live") tiles")
        MapsModule.hatch?(map)
    }

    private func applyStyle(_ style: MapStyle) {
        guard style != appliedStyle else { return }
        if let config = style.configuration() {
            if savedConfiguration == nil {
                // Copy so later edits to a hatch-retained configuration do not alter what clear restores.
                let snapshot = map.preferredConfiguration.copy() as? MKMapConfiguration
                assert(snapshot != nil)
                savedConfiguration = snapshot ?? map.preferredConfiguration
            }
            map.preferredConfiguration = config
        } else if let saved = savedConfiguration {
            map.preferredConfiguration = saved
            savedConfiguration = nil
        }
        appliedStyle = style
        assert((savedConfiguration != nil) == appliedStyle.isAuthored)
    }

    var view: ExactPackagePlatformView { map }
    #if os(iOS) || os(tvOS)
    /// The host clears what is still owed in the map through a controller it contains the map in, so
    /// the map's safe area is what it is to keep clear (LLP 1123 D15)
    var safeArea: ExactPackageSafeArea? { ExactPackageSafeArea(adjustsAdditionalSafeAreaInsets: true) }
    #endif
    private var markers: [Marker] { map.annotations.compactMap { $0 as? Marker } }

    func setProps(_ next: [String: String]) throws {
        let style = try MapStyle.parse(next)
        applying = true
        defer { applying = false }
        applyStyle(style)
        let changed = { (k: String) in self.first || next[k] != self.props[k] }
        var centre: CLLocationCoordinate2D?
        if changed("latitude") || changed("longitude"), let lat = Double(next["latitude"] ?? ""), let lon = Double(next["longitude"] ?? "") {
            centre = CLLocationCoordinate2D(latitude: lat, longitude: lon)
        }
        var zoom: Double?
        if changed("zoomLevel") { zoom = Double(next["zoomLevel"] ?? "") ?? (first ? 12 : nil) }
        // A camera that only echoes the last moveend does not move the map.
        if let last = reported {
            if let c = centre, MapCameraFit.same(c.latitude, last.latitude, step: 1e-6), MapCameraFit.same(c.longitude, last.longitude, step: 1e-6) { centre = nil }
            if MapCameraFit.same(zoom, last.zoom, step: 1e-3) { zoom = nil }
        }
        if centre != nil || zoom != nil { move(centre, zoom, animated: !first) }
        let markersChanged = changed("markers")
        if markersChanged {
            let existingMarkers = markers
            let existingById = Dictionary(existingMarkers.map { ($0.id, $0) }, uniquingKeysWith: { _, latest in latest })
            var retainedImages: [MarkerImageCache.Key: CGImage] = [:]
            for m in existingMarkers {
                if let img = m.image {
                    retainedImages[img.baseKey] = img.base
                    if let selKey = img.selectedKey, let selCg = img.selected {
                        retainedImages[selKey] = selCg
                    }
                }
            }
            reconcileMarkers(parseMarkers(next["markers"] ?? "", retainedImages: retainedImages), existingById: existingById)
        }
        let selectedChanged = changed("selected")
        if selectedChanged {
            currentSelected = next["selected"] ?? ""
        }
        if selectedChanged || markersChanged {
            if let m = markers.first(where: { $0.id == currentSelected }) {
                if !map.selectedAnnotations.contains(where: { ($0 as? Marker)?.id == currentSelected }) {
                    map.selectAnnotation(m, animated: !first)
                }
            } else {
                for a in map.selectedAnnotations { map.deselectAnnotation(a, animated: false) }
                if !selectedChanged && (next["selected"] ?? "").isEmpty {
                    currentSelected = ""
                }
            }
        }
        if let label = next["aria-label"] {
            #if os(macOS)
            map.setAccessibilityLabel(label)
            #else
            map.accessibilityLabel = label
            #endif
        }
        props = next
        first = false
        MapsModule.hatch?(map)
    }

    /// Diff markers by id so live updates keep annotation identity and avoid flicker.
    /// A marker flipping between pin, badge, and image is replaced so MapKit picks the right reuse identifier.
    private func reconcileMarkers(_ specs: [MarkerSpec], existingById: [String: Marker]) {
        var nextIds: Set<String> = []
        var toRemove: [Marker] = []
        var toAdd: [Marker] = []

        for spec in specs {
            nextIds.insert(spec.id)
            if let current = existingById[spec.id] {
                if current.kind != spec.kind {
                    toRemove.append(current)
                    toAdd.append(Marker(spec: spec))
                } else {
                    if current.coordinate.latitude != spec.latitude || current.coordinate.longitude != spec.longitude {
                        current.coordinate = CLLocationCoordinate2D(latitude: spec.latitude, longitude: spec.longitude)
                    }
                    let metaChanged = current.title != spec.title
                        || current.badge != spec.badge
                        || current.image != spec.image
                        || current.imageAuthored != spec.imageAuthored
                        || current.zIndex != spec.zIndex
                    if metaChanged {
                        current.title = spec.title
                        current.badge = spec.badge
                        current.image = spec.image
                        current.imageAuthored = spec.imageAuthored
                        current.zIndex = spec.zIndex
                        if let imageView = map.view(for: current) as? ImageAnnotationView {
                            imageView.configure(marker: current)
                        } else if let badgeView = map.view(for: current) as? BadgeAnnotationView {
                            badgeView.configure(marker: current)
                        } else if let pinView = map.view(for: current) as? MKMarkerAnnotationView {
                            configurePin(pinView, marker: current)
                        }
                    }
                }
            } else {
                toAdd.append(Marker(spec: spec))
            }
        }
        for (id, current) in existingById where !nextIds.contains(id) {
            toRemove.append(current)
        }
        if !toRemove.isEmpty { map.removeAnnotations(toRemove) }
        if !toAdd.isEmpty { map.addAnnotations(toAdd) }
    }

    private func warnOnce(_ key: String, _ message: String) {
        guard !warned.contains(key), warned.count < MarkerImageLimits.maxWarnings else { return }
        warned.insert(key)
        log("map \(id): \(message)")
    }

    private func jsonDouble(_ raw: Any?) -> Double? {
        guard let num = raw as? NSNumber, CFGetTypeID(num) != CFBooleanGetTypeID() else { return nil }
        let value = num.doubleValue
        return value.isFinite ? value : nil
    }

    private var imageDisplayScale: Double {
        #if os(macOS)
        let scale = Double(map.window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2.0)
        #else
        let scale = Double(map.traitCollection.displayScale)
        #endif
        return max(2.0, scale > 0 ? scale : 2.0)
    }

    private func resolveAsset(_ path: String, memo: inout [String: URL?]) -> URL? {
        if let cached = memo[path] { return cached }
        let resolved = asset(path)
        // `memo[path] = nil` removes the key on `[String: URL?]`; `updateValue` caches a miss too.
        memo.updateValue(resolved, forKey: path)
        return resolved
    }

    private func parseAnchor(_ raw: Any?) -> MarkerAnchorSpec {
        guard let raw, !(raw is NSNull) else { return .defaultPin }
        guard let dict = raw as? [String: Any],
              let x = jsonDouble(dict["x"]),
              let y = jsonDouble(dict["y"]),
              x >= 0, x <= 1, y >= 0, y <= 1 else {
            warnOnce("img-anchor", "marker image.anchor: expected {x, y} in [0, 1]")
            return .defaultPin
        }
        return MarkerAnchorSpec(x: x, y: y)
    }

    private func resolveDecodedImage(
        url: URL,
        targetWidth: Int,
        targetHeight: Int,
        retained: [MarkerImageCache.Key: CGImage]
    ) -> (MarkerImageCache.Key, CGImage)? {
        let key = MarkerImageCache.Key(url: url, targetWidth: targetWidth, targetHeight: targetHeight)
        if let kept = retained[key] { return (key, kept) }
        guard let decoded = imageCache.decode(url: url, targetWidth: targetWidth, targetHeight: targetHeight) else { return nil }
        return (key, decoded)
    }

    private func parseImage(
        _ raw: Any?,
        memo: inout [String: URL?],
        retained: [MarkerImageCache.Key: CGImage]
    ) -> (authored: Bool, resolved: ResolvedMarkerImage?) {
        guard let raw, !(raw is NSNull) else { return (false, nil) }
        guard let dict = raw as? [String: Any],
              let src = dict["src"] as? String, !src.isEmpty,
              let width = jsonDouble(dict["width"]),
              let height = jsonDouble(dict["height"]),
              width >= MarkerImageLimits.minSizePx, width <= MarkerImageLimits.maxSizePx,
              height >= MarkerImageLimits.minSizePx, height <= MarkerImageLimits.maxSizePx else {
            warnOnce("img-spec", "marker image: expected non-empty src and width/height in 1..128")
            return (true, nil)
        }
        let anchor = parseAnchor(dict["anchor"])
        let selectedSrc: String?
        if let selRaw = dict["selected"], !(selRaw is NSNull) {
            if let s = selRaw as? String {
                selectedSrc = s.isEmpty ? nil : s
            } else {
                warnOnce("img-sel-type", "marker image.selected: expected string asset path")
                selectedSrc = nil
            }
        } else {
            selectedSrc = nil
        }
        let scale = imageDisplayScale
        let baseWidthPx = max(1, Int(ceil(width * Double(MarkerImageLimits.selectedScale) * scale)))
        let baseHeightPx = max(1, Int(ceil(height * Double(MarkerImageLimits.selectedScale) * scale)))
        let selectedWidthPx = max(1, Int(ceil(width * scale)))
        let selectedHeightPx = max(1, Int(ceil(height * scale)))
        guard let srcUrl = resolveAsset(src, memo: &memo) else {
            warnOnce("img-src-missing", "marker image.src: missing or disallowed asset")
            return (true, nil)
        }
        guard let (baseKey, baseCg) = resolveDecodedImage(url: srcUrl, targetWidth: baseWidthPx, targetHeight: baseHeightPx, retained: retained) else {
            warnOnce("img-src-decode", "marker image.src: unreadable or oversized image")
            return (true, nil)
        }
        var selectedKey: MarkerImageCache.Key?
        var selectedCg: CGImage?
        if let selectedSrc {
            if let selUrl = resolveAsset(selectedSrc, memo: &memo) {
                if let (selKey, selImg) = resolveDecodedImage(url: selUrl, targetWidth: selectedWidthPx, targetHeight: selectedHeightPx, retained: retained) {
                    selectedKey = selKey
                    selectedCg = selImg
                } else {
                    warnOnce("img-sel-decode", "marker image.selected: unreadable or oversized image")
                }
            } else {
                warnOnce("img-sel-missing", "marker image.selected: missing or disallowed asset")
            }
        }
        let spec = MarkerImageSpec(src: src, width: width, height: height, anchor: anchor, selected: selectedCg != nil ? selectedSrc : nil)
        return (true, ResolvedMarkerImage(spec: spec, baseKey: baseKey, base: baseCg, selectedKey: selectedKey, selected: selectedCg))
    }

    private func parseColor(_ raw: Any?) -> SchemeColor? {
        guard let str = raw as? String, !str.isEmpty else { return nil }
        if let parsed = SchemeColor.parse(str) { return parsed }
        warnOnce("color:\(str)", "invalid badge color \(str)")
        return nil
    }

    private func parseBadgeColors(_ raw: Any?) -> BadgeColorsSpec? {
        guard let dict = raw as? [String: Any] else { return nil }
        return BadgeColorsSpec(
            backgroundColor: parseColor(dict["backgroundColor"]),
            color: parseColor(dict["color"]),
            borderColor: parseColor(dict["borderColor"])
        )
    }

    private func parseBadge(_ raw: Any?) -> BadgeSpec? {
        guard let dict = raw as? [String: Any], let rawLabel = dict["label"] as? String else { return nil }
        let label = rawLabel.split { $0.isWhitespace }.joined(separator: " ")
        guard !label.isEmpty else { return nil }
        let base = parseBadgeColors(dict) ?? BadgeColorsSpec(backgroundColor: nil, color: nil, borderColor: nil)
        return BadgeSpec(label: label, base: base, selected: parseBadgeColors(dict["selected"]))
    }

    private func parseMarkers(_ text: String, retainedImages: [MarkerImageCache.Key: CGImage]) -> [MarkerSpec] {
        guard let data = text.data(using: .utf8), let list = (try? JSONSerialization.jsonObject(with: data)) as? [[String: Any]] else { return [] }
        var urlMemo: [String: URL?] = [:]
        return list.compactMap { m in
            guard let id = m["id"] as? String, let lat = jsonDouble(m["latitude"]), let lon = jsonDouble(m["longitude"]) else { return nil }
            let z = jsonDouble(m["zIndex"]).map { Int(max(Double(Int32.min), min(Double(Int32.max), $0.rounded(.towardZero)))) } ?? 0
            let (imageAuthored, resolvedImage) = parseImage(m["image"], memo: &urlMemo, retained: retainedImages)
            return MarkerSpec(
                id: id,
                latitude: lat,
                longitude: lon,
                title: m["title"] as? String,
                badge: parseBadge(m["badge"]),
                image: resolvedImage,
                imageAuthored: imageAuthored,
                zIndex: z
            )
        }
    }

    private func configurePin(_ view: MKMarkerAnnotationView, marker: Marker) {
        view.annotation = marker
        view.canShowCallout = false
        view.zPriority = mapZPriority(marker.zIndex)
        view.selectedZPriority = .max
        #if os(macOS)
        view.setAccessibilityLabel(marker.accessibleName)
        #else
        view.accessibilityLabel = marker.accessibleName
        #endif
    }

    // MARK: the camera (D1)

    /// What the layout margins (the safe area included) leave of the map, in its own points.
    private var fitArea: MapCameraFit.Rect {
        #if os(iOS) || os(tvOS)
        let m = map.layoutMargins
        let margins = MapCameraFit.Margins(top: Double(m.top), left: Double(m.left), bottom: Double(m.bottom), right: Double(m.right))
        #else
        let margins = MapCameraFit.Margins()
        #endif
        return MapCameraFit.area(width: Double(map.bounds.width), height: Double(map.bounds.height), margins: margins)
    }

    /// The scale on screen, measured between two points beside the centre, so that it does not depend on which area
    /// `visibleMapRect` covers.
    private var zoom: Double {
        let width = Double(map.bounds.width)
        guard width > 0, map.visibleMapRect.size.width > 0 else { return 12 }
        let area = fitArea, span = area.width / 4
        let y = area.y + area.height / 2, x = area.x + area.width / 2
        let a = map.convert(CGPoint(x: x - span / 2, y: y), toCoordinateFrom: map)
        let b = map.convert(CGPoint(x: x + span / 2, y: y), toCoordinateFrom: map)
        if CLLocationCoordinate2DIsValid(a), CLLocationCoordinate2DIsValid(b) {
            let p = MKMapPoint(a), q = MKMapPoint(b), world = MKMapSize.world.width
            var dx = abs(q.x - p.x)
            if dx > world / 2 { dx = world - dx }
            let points = hypot(dx, q.y - p.y)
            if points > 0, points.isFinite { return MapCameraFit.zoom(scale: points / span) }
        }
        return MapCameraFit.zoom(scale: map.visibleMapRect.size.width / width)
    }

    /// Move to `centre` (or the current one) at `zoom` (or the current one).
    private func move(_ centre: CLLocationCoordinate2D?, _ zoom: Double?, animated: Bool) {
        let size = map.bounds.size
        guard size.width > 0, size.height > 0 else {
            pending = (centre ?? pending?.0, zoom ?? pending?.1)
            return
        }
        reported = nil
        let at = MKMapPoint(centre ?? map.centerCoordinate)
        let r = MapCameraFit.target(x: at.x, y: at.y, zoom: zoom ?? self.zoom, area: fitArea)
        map.setVisibleMapRect(MKMapRect(x: r.x, y: r.y, width: r.width, height: r.height), animated: animated)
    }

    private func camera() -> [String: Any] {
        let c = map.centerCoordinate
        let round = { (n: Double, places: Double) in (n * pow(10, places)).rounded() / pow(10, places) }
        let latitude = round(c.latitude, 6), longitude = round(c.longitude, 6), z = round(zoom, 3)
        reported = (latitude, longitude, z)
        return ["latitude": latitude, "longitude": longitude, "zoom": z,
                "apple": ["heading": round(map.camera.heading, 2), "pitch": round(Double(map.camera.pitch), 2)]]
    }

    // MARK: MKMapViewDelegate

    func mapView(_ mapView: MKMapView, regionDidChangeAnimated animated: Bool) {
        guard case .none = pending, map.bounds.width > 0 else { return }
        let c = camera()
        log("map \(id): moveend \(c["latitude"]!) \(c["longitude"]!) \(c["zoom"]!)")
        events.emit("moveend", [c])
    }

    func mapView(_ mapView: MKMapView, didSelect view: MKAnnotationView) {
        guard !applying, let marker = view.annotation as? Marker, marker.id != currentSelected else { return }
        log("map \(id): selected \(marker.id)")
        currentSelected = marker.id
        events.change(marker.id)
    }

    func mapView(_ mapView: MKMapView, didDeselect view: MKAnnotationView) {
        guard !applying, view.annotation is Marker, !currentSelected.isEmpty else { return }
        DispatchQueue.main.async { [self] in
            // A deselection followed by another marker's selection is that selection.
            guard map.selectedAnnotations.isEmpty, !currentSelected.isEmpty else { return }
            log("map \(id): selected none")
            currentSelected = ""
            events.change("")
        }
    }

    func mapView(_ mapView: MKMapView, viewFor annotation: MKAnnotation) -> MKAnnotationView? {
        guard let marker = annotation as? Marker else { return nil }
        switch marker.kind {
        case .image:
            let view = mapView.dequeueReusableAnnotationView(withIdentifier: ImageAnnotationView.reuseId) as? ImageAnnotationView
                ?? ImageAnnotationView(annotation: marker, reuseIdentifier: ImageAnnotationView.reuseId)
            view.configure(marker: marker)
            return view
        case .badge:
            let view = mapView.dequeueReusableAnnotationView(withIdentifier: BadgeAnnotationView.reuseId) as? BadgeAnnotationView
                ?? BadgeAnnotationView(annotation: marker, reuseIdentifier: BadgeAnnotationView.reuseId)
            view.configure(marker: marker)
            return view
        case .pin:
            let view = mapView.dequeueReusableAnnotationView(withIdentifier: "marker") as? MKMarkerAnnotationView
                ?? MKMarkerAnnotationView(annotation: marker, reuseIdentifier: "marker")
            configurePin(view, marker: marker)
            return view
        }
    }

    func mapView(_ mapView: MKMapView, rendererFor overlay: MKOverlay) -> MKOverlayRenderer {
        if let tiles = overlay as? MKTileOverlay { return MKTileOverlayRenderer(tileOverlay: tiles) }
        return MKOverlayRenderer(overlay: overlay)
    }

    func destroy() {
        let finish = onDestroy
        onDestroy = nil
        map.delegate = nil
        map.markers = { [] }
        map.laidOut = {}
        map.removeAnnotations(map.annotations)
        map.removeOverlays(map.overlays)
        imageCache.clear()
        finish?(self)
    }
}

/// §12's plain tiles: a flat colour with each tile's edges, the same at
/// every zoom, so the map's content is stable and nothing is fetched.
final class PlainTiles: MKTileOverlay {
    private static let png: Data = {
        let side = 256
        let space = CGColorSpaceCreateDeviceRGB()
        guard let cg = CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side * 4, space: space,
                                 bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return Data() }
        cg.setFillColor(CGColor(red: 0.91, green: 0.925, blue: 0.937, alpha: 1))
        cg.fill(CGRect(x: 0, y: 0, width: side, height: side))
        cg.setFillColor(CGColor(red: 0.788, green: 0.82, blue: 0.847, alpha: 1))
        cg.fill(CGRect(x: side - 1, y: 0, width: 1, height: side))
        cg.fill(CGRect(x: 0, y: 0, width: side, height: 1))
        guard let image = cg.makeImage() else { return Data() }
        let out = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(out, "public.png" as CFString, 1, nil) else { return Data() }
        CGImageDestinationAddImage(dest, image, nil)
        CGImageDestinationFinalize(dest)
        return out as Data
    }()

    override func loadTile(at path: MKTileOverlayPath, result: @escaping (Data?, Error?) -> Void) {
        result(Self.png, nil)
    }
}
