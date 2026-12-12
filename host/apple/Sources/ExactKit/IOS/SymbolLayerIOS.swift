// Static SF Symbols, SVG icon paths, and icon assets rendered directly into a bare
// `CALayer` (`SymbolLayer`) with a bounded raster cache on iOS and tvOS (`#3312` Ask 2).
// Symbols with an authored symbol effect keep a `UIImageView` (`symbolView`), since
// `addSymbolEffect` and `setSymbolImage(_:contentTransition:)` exist only on `UIImageView`.
#if os(iOS) || os(tvOS)
import UIKit
import ExactCore

/// A bare `CALayer` (no `UIView`) displaying a static symbol's rasterized bitmap.
package final class SymbolLayer: BoxPartLayer {
    var rasterKey: SymbolRasterKey?
    var pathTemplate: UIImage?
    var pathTemplateGeometry: (size: CGSize, crop: CGRect)?
    var maskGeometry: (rect: CGRect, bounds: CGRect, radii: [CGFloat], shape: String?)?
    /// The rendered `UIImage` currently displayed (retained for tint/original inspection and cache identity).
    package private(set) var renderedImage: UIImage?
    /// The resolved ink/tint color baked into the current raster, when applicable.
    package private(set) var resolvedTint: UIColor?
    /// The effective symbol configuration used for the current SF Symbol raster.
    package private(set) var resolvedConfiguration: UIImage.SymbolConfiguration?

    func setRendered(cgImage: CGImage?, image: UIImage?, scale: CGFloat, gravity: CALayerContentsGravity,
                     tint: UIColor?, config: UIImage.SymbolConfiguration?, key: SymbolRasterKey?) {
        if (contents as AnyObject?) !== cgImage { contents = cgImage }
        if contentsScale != scale { contentsScale = scale }
        if contentsGravity != gravity { contentsGravity = gravity }
        renderedImage = image
        resolvedTint = tint
        resolvedConfiguration = config
        rasterKey = key
    }

    func clearPathTemplate() {
        pathTemplate = nil
        pathTemplateGeometry = nil
    }
}

/// Extended-sRGB RGBA bit representation of a resolved `UIColor`, distinguishing sRGB and Display P3
/// values without allocating `CGColor` objects inside cache lookups.
struct SymbolRGBAKey: Hashable {
    let r: UInt64, g: UInt64, b: UInt64, a: UInt64
    private static let extendedSRGB = CGColorSpace(name: CGColorSpace.extendedSRGB)!

    init(_ color: UIColor) {
        let converted = color.cgColor.converted(to: Self.extendedSRGB, intent: .defaultIntent, options: nil)
        if let c = converted?.components, c.count >= 4 {
            r = Double(c[0]).bitPattern; g = Double(c[1]).bitPattern
            b = Double(c[2]).bitPattern; a = Double(c[3]).bitPattern
        } else {
            var rf: CGFloat = 0, gf: CGFloat = 0, bf: CGFloat = 0, af: CGFloat = 0
            color.getRed(&rf, green: &gf, blue: &bf, alpha: &af)
            r = Double(rf).bitPattern; g = Double(gf).bitPattern
            b = Double(bf).bitPattern; a = Double(af).bitPattern
        }
    }
}

struct SymbolBaseKey: Hashable {
    let name: String
    let pointsBits: UInt64
    let weightIndex: UInt8
    let listSymbol: Bool
    let contentSizeRaw: String
    let variableValueBits: UInt64
}

struct SymbolRasterKey: Hashable {
    let source: String
    let name: String
    let pointsBits: UInt64
    let weightIndex: UInt8
    let listSymbol: Bool
    let variableValueBits: UInt64
    let renderingMode: UInt8 // 0=mono, 1=hierarchical, 2=palette, 3=multicolor, 4=originalAsset, 5=path
    let colors: [SymbolRGBAKey]
    let pixelWidth: Int
    let pixelHeight: Int
    let scaleBits: UInt64
    let styleRaw: Int
    let legibilityRaw: Int
    let contrastRaw: Int
    let directionRaw: Int
    let levelRaw: Int
    let contentSizeRaw: String
    let fillRule: UInt8
    let cropX: UInt64, cropY: UInt64, cropW: UInt64, cropH: UInt64
}

struct SymbolRasterEntry {
    let cgImage: CGImage
    let image: UIImage
    let bytes: Int
}

/// Bounded LRU cache for rasterized static symbols and base SF Symbol `UIImage` handles.
/// Clears automatically on `UIApplication.didReceiveMemoryWarningNotification` and on `clear()`.
package final class SymbolRasterCache {
    package static let shared = SymbolRasterCache()
    private static let maxRasterDimension = 2048

    private final class Node {
        let key: SymbolRasterKey
        var entry: SymbolRasterEntry
        var prev: Node?
        weak var next: Node?
        init(key: SymbolRasterKey, entry: SymbolRasterEntry) { self.key = key; self.entry = entry }
    }

    private let lock = NSLock()
    private var entries: [SymbolRasterKey: Node] = [:]
    private var head: Node? // most recently used
    private var tail: Node? // least recently used
    private var totalBytes = 0
    private var baseImages: [SymbolBaseKey: UIImage?] = [:]
    private var memoryObserver: NSObjectProtocol?

    package var countLimit: Int = 256
    package var byteLimit: Int = 8 * 1024 * 1024
    package var maxEntryBytes: Int = 1024 * 1024
    package private(set) var hits: Int = 0
    package private(set) var misses: Int = 0
    package var count: Int { lock.lock(); defer { lock.unlock() }; return entries.count }
    package var bytes: Int { lock.lock(); defer { lock.unlock() }; return totalBytes }

    /// Single offscreen scratch view reused ONLY on multicolor SF Symbol cache misses so UIKit's
    /// multicolor layer compositing preserves fixed-color layers while applying custom tint layers.
    private lazy var multicolorScratch: UIImageView = {
        let v = UIImageView()
        v.contentMode = .scaleAspectFit
        v.backgroundColor = .clear
        v.isOpaque = false
        return v
    }()

    private init() {
        memoryObserver = NotificationCenter.default.addObserver(
            forName: UIApplication.didReceiveMemoryWarningNotification,
            object: nil,
            queue: nil
        ) { [weak self] _ in
            self?.clear()
        }
    }

    deinit {
        if let memoryObserver { NotificationCenter.default.removeObserver(memoryObserver) }
    }

    package func clear() {
        lock.lock()
        entries.removeAll(keepingCapacity: false)
        head = nil
        tail = nil
        totalBytes = 0
        baseImages.removeAll(keepingCapacity: false)
        lock.unlock()
        InkedPathCache.clear()
    }

    package func resetStats() {
        lock.lock()
        hits = 0
        misses = 0
        lock.unlock()
    }

    func baseImage(for key: SymbolBaseKey, make: () -> UIImage?) -> UIImage? {
        lock.lock()
        if let cached = baseImages[key] {
            lock.unlock()
            return cached
        }
        lock.unlock()
        let made = make()
        lock.lock()
        if baseImages.count >= countLimit { baseImages.removeAll(keepingCapacity: true) }
        baseImages[key] = made
        lock.unlock()
        return made
    }

    func raster(for key: SymbolRasterKey, make: () -> SymbolRasterEntry?) -> SymbolRasterEntry? {
        lock.lock()
        if let node = entries[key] {
            promoteLocked(node)
            hits &+= 1
            let entry = node.entry
            lock.unlock()
            return entry
        }
        misses &+= 1
        lock.unlock()

        guard let entry = make() else { return nil }
        guard entry.bytes <= maxEntryBytes else { return entry }

        lock.lock()
        if let existing = entries[key] {
            totalBytes -= existing.entry.bytes
            existing.entry = entry
            totalBytes += entry.bytes
            promoteLocked(existing)
        } else {
            let node = Node(key: key, entry: entry)
            entries[key] = node
            insertHeadLocked(node)
            totalBytes += entry.bytes
        }
        evictLocked()
        lock.unlock()
        return entry
    }

    /// Rasterizes a multicolor SF Symbol offscreen through the single module-private scratch view
    /// (never added to any window) so fixed multicolor layers keep their palette while tinted layers
    /// take `tint`. Must be called on the main thread.
    func renderMulticolor(baseImage: UIImage, config: UIImage.SymbolConfiguration, tint: UIColor,
                          drawSize: CGSize, scale: CGFloat, traits: UITraitCollection) -> SymbolRasterEntry? {
        let scratch = multicolorScratch
        scratch.bounds = CGRect(origin: .zero, size: drawSize)
        scratch.image = baseImage
        scratch.preferredSymbolConfiguration = config
        scratch.tintColor = tint
        scratch.tintAdjustmentMode = .normal
        scratch.traitOverrides.userInterfaceStyle = traits.userInterfaceStyle
        scratch.traitOverrides.legibilityWeight = traits.legibilityWeight
        scratch.traitOverrides.accessibilityContrast = traits.accessibilityContrast
        scratch.traitOverrides.layoutDirection = traits.layoutDirection
        scratch.traitOverrides.preferredContentSizeCategory = traits.preferredContentSizeCategory
        scratch.traitOverrides.displayScale = scale
        #if os(iOS)
        scratch.traitOverrides.userInterfaceLevel = traits.userInterfaceLevel
        #endif
        scratch.layoutIfNeeded()
        scratch.layer.displayIfNeeded()
        let format = UIGraphicsImageRendererFormat(for: traits)
        format.scale = scale
        format.opaque = false
        let rendered = UIGraphicsImageRenderer(size: drawSize, format: format).image { ctx in
            traits.performAsCurrent {
                scratch.layer.render(in: ctx.cgContext)
            }
        }
        scratch.image = nil
        guard let cg = rendered.cgImage else { return nil }
        return SymbolRasterEntry(cgImage: cg, image: rendered.withRenderingMode(.alwaysOriginal),
                                 bytes: max(1, cg.width * cg.height * 4))
    }

    static func cappedDrawSize(natural: CGSize, in bounds: CGSize, scale: CGFloat) -> (canvasSize: CGSize, drawRect: CGRect, pixelW: Int, pixelH: Int)? {
        guard natural.width > 0, natural.height > 0, bounds.width > 0, bounds.height > 0 else { return nil }
        let s = min(bounds.width / natural.width, bounds.height / natural.height)
        var w = natural.width * s
        var h = natural.height * s
        let maxPt = CGFloat(maxRasterDimension) / max(1, scale)
        let largest = max(w, h)
        if largest > maxPt {
            let down = maxPt / largest
            w *= down
            h *= down
        }
        let pw = max(1, Int(ceil(w * scale)))
        let ph = max(1, Int(ceil(h * scale)))
        let canvas = CGSize(width: CGFloat(pw) / scale, height: CGFloat(ph) / scale)
        let drawRect = CGRect(x: (canvas.width - w) * 0.5, y: (canvas.height - h) * 0.5, width: w, height: h)
        return (canvas, drawRect, pw, ph)
    }

    private func insertHeadLocked(_ node: Node) {
        node.prev = nil
        node.next = head
        head?.prev = node
        head = node
        if tail == nil { tail = node }
    }

    private func promoteLocked(_ node: Node) {
        guard head !== node else { return }
        let p = node.prev, n = node.next
        p?.next = n
        n?.prev = p
        if tail === node { tail = p }
        insertHeadLocked(node)
    }

    private func evictLocked() {
        while (entries.count > countLimit || totalBytes > byteLimit), let victim = tail {
            entries.removeValue(forKey: victim.key)
            totalBytes -= victim.entry.bytes
            tail = victim.prev
            tail?.next = nil
            if head === victim { head = nil }
            victim.prev = nil
            victim.next = nil
        }
    }
}

extension NodeView {
    // A symbol's box is Exact's; static symbols render into a bare `SymbolLayer`,
    // while symbols with authored effects keep a `UIImageView`.
    func clearSymbol() {
        symbolView?.removeFromSuperview(); symbolView = nil
        symbolLayer?.removeFromSuperlayer(); symbolLayer = nil
        symbolKey = nil; symbolFound = false
    }

    func updateSymbol() {
        guard kind == "image", let source = imageSource, source.hasPrefix("symbol:") else { return }
        let name = props["symbolName"] ?? "", points = number("font_size", PageFacts.defaultRootFontSize), weight = number("font_weight", 400)
        let key = "\(source):\(name):\(points):\(weight):\(symbolLookKey)" + (props["symbolFillRule"].map { ":\($0)" } ?? "")
        let keyChanged = symbolKey != key
        if keyChanged {
            symbolKey = key; loadGeneration += 1
            let generation = loadGeneration
            if name.isEmpty {
                image = faceSymbol.flatMap { FaceSymbol.image($0, points: points) }
            } else {
                let weightIdx = UInt8(min(8, max(0, Int((weight / 100).rounded()) - 1)))
                let baseKey = SymbolBaseKey(
                    name: name, pointsBits: Double(points).bitPattern, weightIndex: weightIdx,
                    listSymbol: drawsListSymbol,
                    contentSizeRaw: drawsListSymbol ? traitCollection.preferredContentSizeCategory.rawValue : "",
                    variableValueBits: Double(number("symbol_value", -1)).bitPattern
                )
                image = SymbolRasterCache.shared.baseImage(for: baseKey) {
                    symbolImage(name, symbolShape(SymbolMeasure.configuration(points: points, weight: weight)))
                }
            }
            symbolFound = image != nil; if points <= 0 { image = nil }
            if name.isEmpty, props["symbolPath"] == nil, props["symbolAsset"] == nil, !source.hasPrefix("symbol:sf/"), source != "symbol:", symbolRefusal != source { symbolRefusal = source; presenter?.session?.log("image \(sourceWithoutQuery(source)) refused: unknown symbol role") }
            if !name.isEmpty || props["symbolAsset"] != nil || source.hasPrefix("symbol:sf/") || source == "symbol:" { symbolRefusal = nil }
            // The symbol's size when the kernel's measurer could not say.
            let intrinsicSize: CGSize? = (props["symbolAsset"] != nil || props["symbolPath"] != nil || (!drawsListSymbol && image != nil))
                ? image?.size
                : SymbolMeasure.size(name, points: points, weight: weight)
            presenter?.queueIntrinsicSize(self, generation: generation, intrinsicSize)
        }
        if needsSymbolView {
            let promoted = symbolView == nil
            if let sl = symbolLayer { sl.removeFromSuperlayer(); symbolLayer = nil }
            let leaf = symbolView ?? UIImageView()
            if promoted { symbolView = leaf; (clipBox ?? self).addSubview(leaf) }
            if keyChanged || promoted {
                // What the image says is its node's (`aria-label`), never the
                // name UIKit gives the symbol, which a cell gathering its
                // children's words would read ("checkmark.circle" is "selected").
                SymbolEffectState.of(leaf).clearPathTemplate()
                showSymbol(image, on: leaf); leaf.isAccessibilityElement = false; leaf.accessibilityElementsHidden = true; leaf.isUserInteractionEnabled = false
            }
            leaf.preferredSymbolConfiguration = symbolConfiguration(SymbolMeasure.configuration(points: points, weight: weight))
            applySymbolEffect(leaf)
        } else {
            if let leaf = symbolView {
                applySymbolEffect(leaf)
                leaf.removeFromSuperview()
                symbolView = nil
            }
            let sl = symbolLayer ?? SymbolLayer()
            if symbolLayer == nil { symbolLayer = sl }
            attachSymbolLayer(sl)
            if keyChanged {
                sl.clearPathTemplate()
                sl.rasterKey = nil
            }
        }
        layoutSymbol()
    }

    /// Whether this symbol requires a `UIImageView` (`symbolView`) because an SF Symbol effect or
    /// effect-value binding is authored; static symbols render into a bare `SymbolLayer` instead.
    var needsSymbolView: Bool {
        if let effect = style["symbol_effect"]?.string, !effect.isEmpty, effect != "none" { return true }
        return props["symbolEffectValue"] != nil
    }

    /// Whether this node's `SymbolLayer` resolves any of its ink from `tintColor` (inherited accent,
    /// `Highlight`, a list cell's default tint, a tint-referencing palette, or an uncolored multicolor
    /// symbol), and must refresh when `tintColorDidChange()` fires.
    var symbolUsesTint: Bool {
        guard symbolLayer != nil else { return false }
        if inkTintShare != nil { return true }
        let mode = style["symbol_rendering"]?.string
        if mode == "palette", style["symbol_palette"]?.namesTint == true { return true }
        if mode == "multicolor", drawnSymbolInk == nil { return true }
        return false
    }

    func attachSymbolLayer(_ layer: SymbolLayer) {
        if let box = clipBox {
            if layer.superlayer !== box.layer { box.layer.addSublayer(layer) }
        } else if layer.superlayer !== self.layer {
            insertBoxSublayer(layer)
        }
        layer.isHidden = cssVisibilityHidden
    }

    /// Refresh a static `SymbolLayer` after a tint, trait, or window change without re-running full
    /// `updateSymbol` when the underlying glyph identity did not change.
    func refreshSymbolLayer() {
        guard symbolLayer != nil else { return }
        layoutSymbol()
    }

    func effectiveSymbolTraits(scale: CGFloat) -> UITraitCollection {
        if abs(traitCollection.displayScale - scale) < 0.01 { return traitCollection }
        return traitCollection.modifyingTraits { $0.displayScale = scale }
    }

    private func resolvedTint(share: CGFloat, traits: UITraitCollection) -> UIColor {
        let base = tintColor.resolvedColor(with: traits)
        return share >= 1 ? base : base.withAlphaComponent(share)
    }

    func resolveMonochromeInk(traits: UITraitCollection) -> UIColor {
        if let share = inkTintShare { return resolvedTint(share: share, traits: traits) }
        return (drawnSymbolInk ?? .label).resolvedColor(with: traits)
    }

    func layoutSymbolLayer(_ layer: SymbolLayer) {
        let content = contentBox()
        let fit = listSymbol ? "none" : style["object_fit"]?.string ?? "fill"
        if layer.masksToBounds != !listSymbol { layer.masksToBounds = !listSymbol }
        let scale = max(1, window?.screen.scale ?? traitCollection.displayScale)
        let traits = effectiveSymbolTraits(scale: scale)

        if props["symbolPath"] != nil {
            let box = IconPath.viewBox(props["symbolViewBox"] ?? "")
            let rect = IconPath.placed(viewBox: box, em: number("font_size", PageFacts.defaultRootFontSize), fit: fit,
                                       position: style["object_position"]?.array, in: content)
            let visible = listSymbol ? rect : rect.intersection(content)
            let crop = visible.isEmpty ? .zero : visible.offsetBy(dx: -rect.minX, dy: -rect.minY)
            if layer.pathTemplateGeometry?.size != rect.size || layer.pathTemplateGeometry?.crop != crop {
                layer.pathTemplateGeometry = (rect.size, crop)
                layer.pathTemplate = iconPathImage(size: rect.size, crop: crop)
            }
            let frame = visible.isEmpty ? .zero : visible
            if layer.frame != frame { layer.frame = frame }
            let ink = resolveMonochromeInk(traits: traits)
            if let template = layer.pathTemplate, !frame.isEmpty {
                let key = makeSymbolRasterKey(
                    mode: 5, colors: [SymbolRGBAKey(ink)],
                    pixelW: max(1, Int(ceil(frame.width * scale))),
                    pixelH: max(1, Int(ceil(frame.height * scale))),
                    scale: scale, traits: traits,
                    fillRule: props["symbolFillRule"] == "evenodd" ? 1 : 0,
                    crop: crop
                )
                if layer.rasterKey != key || layer.contents == nil {
                    let inked = inkedPathImage(template, color: ink) ?? template
                    layer.setRendered(cgImage: inked.cgImage, image: inked, scale: inked.scale,
                                      gravity: .resize, tint: ink, config: nil, key: key)
                }
            } else {
                layer.setRendered(cgImage: nil, image: nil, scale: scale, gravity: .resize, tint: ink, config: nil, key: nil)
            }
            updateSymbolLayerMask(layer, content: content)
            return
        }

        let natural = image?.size ?? .zero
        let rect = IconPath.placed(natural: natural, fit: fit, position: style["object_position"]?.array, in: content)
        if layer.frame != rect { layer.frame = rect }

        guard let baseImage = image,
              let sized = SymbolRasterCache.cappedDrawSize(natural: natural, in: rect.size, scale: scale) else {
            layer.setRendered(cgImage: nil, image: nil, scale: scale, gravity: .resizeAspect, tint: nil, config: nil, key: nil)
            updateSymbolLayerMask(layer, content: content)
            return
        }

        let name = props["symbolName"] ?? ""
        if name.isEmpty {
            // Bundled icon asset (`symbolAsset`): original multicolor keeps its pixels; template tints.
            let original = faceSymbol.map(FaceSymbol.isOriginal) == true
            let ink = original ? nil : resolveMonochromeInk(traits: traits)
            let key = makeSymbolRasterKey(
                mode: original ? 4 : 0, colors: ink.map { [SymbolRGBAKey($0)] } ?? [],
                pixelW: sized.pixelW, pixelH: sized.pixelH, scale: scale, traits: traits
            )
            if layer.rasterKey != key || layer.contents == nil {
                let entry = SymbolRasterCache.shared.raster(for: key) {
                    let format = UIGraphicsImageRendererFormat(for: traits)
                    format.scale = scale; format.opaque = false
                    let source = ink.map { baseImage.withTintColor($0, renderingMode: .alwaysOriginal) } ?? baseImage
                    let rendered = UIGraphicsImageRenderer(size: sized.canvasSize, format: format).image { _ in
                        traits.performAsCurrent { source.draw(in: sized.drawRect) }
                    }
                    guard let cg = rendered.cgImage else { return nil }
                    return SymbolRasterEntry(cgImage: cg, image: rendered.withRenderingMode(.alwaysOriginal),
                                             bytes: max(1, cg.width * cg.height * 4))
                }
                layer.setRendered(cgImage: entry?.cgImage, image: entry?.image, scale: scale,
                                  gravity: .resizeAspect, tint: ink, config: nil, key: key)
            }
            updateSymbolLayerMask(layer, content: content)
            return
        }

        // SF Symbol: resolve rendering mode, concrete colors, and trait-bound configuration.
        let points = number("font_size", PageFacts.defaultRootFontSize)
        let weight = number("font_weight", 400)
        let shapeConfig = symbolShape(SymbolMeasure.configuration(points: points, weight: weight))
        let modeName = style["symbol_rendering"]?.string

        let modeCode: UInt8
        let resolvedColors: [UIColor]
        let effectiveConfig: UIImage.SymbolConfiguration
        let recordedTint: UIColor?

        switch modeName {
        case "hierarchical":
            let ink = inkTintShare.map { resolvedTint(share: $0, traits: traits) }
                ?? drawnSymbolInk?.resolvedColor(with: traits)
                ?? resolvedTint(share: CGFloat(accentTintShare), traits: traits)
            modeCode = 1
            resolvedColors = [ink]
            effectiveConfig = shapeConfig.applying(UIImage.SymbolConfiguration(hierarchicalColor: ink))
            recordedTint = ink
        case "palette":
            let palette = (style["symbol_palette"]?.array ?? []).compactMap { c -> UIColor? in
                if let alpha = c.tintAlpha { return resolvedTint(share: CGFloat(alpha * accentTintShare), traits: traits) }
                return c.channels(dark: traits.userInterfaceStyle == .dark, contrast: drawsHighContrast, elevated: drawsElevated)
                    .map(TextEngine.color)?.resolvedColor(with: traits)
            }
            if palette.isEmpty {
                let ink = resolveMonochromeInk(traits: traits)
                modeCode = 0
                resolvedColors = [ink]
                effectiveConfig = shapeConfig
                recordedTint = ink
            } else {
                modeCode = 2
                resolvedColors = palette
                effectiveConfig = shapeConfig.applying(UIImage.SymbolConfiguration(paletteColors: palette))
                recordedTint = inkTintShare.map { resolvedTint(share: $0, traits: traits) }
                    ?? drawnSymbolInk?.resolvedColor(with: traits)
            }
        case "multicolor":
            let tint = inkTintShare.map { resolvedTint(share: $0, traits: traits) }
                ?? drawnSymbolInk?.resolvedColor(with: traits)
                ?? resolvedTint(share: CGFloat(accentTintShare), traits: traits)
            modeCode = 3
            resolvedColors = [tint]
            effectiveConfig = shapeConfig.applying(UIImage.SymbolConfiguration.preferringMulticolor())
            recordedTint = tint
        default:
            let ink = resolveMonochromeInk(traits: traits)
            modeCode = 0
            resolvedColors = [ink]
            effectiveConfig = shapeConfig
            recordedTint = ink
        }

        let key = makeSymbolRasterKey(
            mode: modeCode, colors: resolvedColors.map(SymbolRGBAKey.init),
            pixelW: sized.pixelW, pixelH: sized.pixelH, scale: scale, traits: traits
        )
        if layer.rasterKey != key || layer.contents == nil {
            let value = number("symbol_value", -1)
            let fullConfig = effectiveConfig.withTraitCollection(traits)
            let entry = SymbolRasterCache.shared.raster(for: key) {
                if modeCode == 3, let tint = resolvedColors.first {
                    return SymbolRasterCache.shared.renderMulticolor(
                        baseImage: baseImage, config: effectiveConfig, tint: tint,
                        drawSize: sized.canvasSize, scale: scale, traits: traits
                    )
                }
                let configured: UIImage? = {
                    if value >= 0 { return UIImage(systemName: name, variableValue: Double(value), configuration: fullConfig) }
                    return UIImage(systemName: name, withConfiguration: fullConfig)
                }()
                guard var drawImage = configured else { return nil }
                if modeCode == 0, let ink = resolvedColors.first {
                    drawImage = drawImage.withTintColor(ink, renderingMode: .alwaysOriginal)
                }
                let format = UIGraphicsImageRendererFormat(for: traits)
                format.scale = scale; format.opaque = false
                let rendered = UIGraphicsImageRenderer(size: sized.canvasSize, format: format).image { _ in
                    traits.performAsCurrent { drawImage.draw(in: sized.drawRect) }
                }
                guard let cg = rendered.cgImage else { return nil }
                return SymbolRasterEntry(cgImage: cg, image: rendered.withRenderingMode(.alwaysOriginal),
                                         bytes: max(1, cg.width * cg.height * 4))
            }
            layer.setRendered(cgImage: entry?.cgImage, image: entry?.image, scale: scale,
                              gravity: .resizeAspect, tint: recordedTint, config: effectiveConfig, key: key)
        }
        updateSymbolLayerMask(layer, content: content)
    }

    private func makeSymbolRasterKey(mode: UInt8, colors: [SymbolRGBAKey], pixelW: Int, pixelH: Int,
                                     scale: CGFloat, traits: UITraitCollection, fillRule: UInt8 = 0,
                                     crop: CGRect = .zero) -> SymbolRasterKey {
        let points = number("font_size", PageFacts.defaultRootFontSize)
        let weight = number("font_weight", 400)
        let weightIdx = UInt8(min(8, max(0, Int((weight / 100).rounded()) - 1)))
        let value = number("symbol_value", -1)
        #if os(iOS)
        let levelRaw = traits.userInterfaceLevel.rawValue
        #else
        let levelRaw = 0
        #endif
        return SymbolRasterKey(
            source: imageSource ?? "",
            name: props["symbolName"] ?? "",
            pointsBits: Double(points).bitPattern,
            weightIndex: weightIdx,
            listSymbol: drawsListSymbol,
            variableValueBits: Double(value).bitPattern,
            renderingMode: mode,
            colors: colors,
            pixelWidth: pixelW,
            pixelHeight: pixelH,
            scaleBits: Double(scale).bitPattern,
            styleRaw: traits.userInterfaceStyle.rawValue,
            legibilityRaw: traits.legibilityWeight.rawValue,
            contrastRaw: traits.accessibilityContrast.rawValue,
            directionRaw: traits.layoutDirection.rawValue,
            levelRaw: levelRaw,
            contentSizeRaw: drawsListSymbol ? traits.preferredContentSizeCategory.rawValue : "",
            fillRule: fillRule,
            cropX: Double(crop.minX).bitPattern,
            cropY: Double(crop.minY).bitPattern,
            cropW: Double(crop.width).bitPattern,
            cropH: Double(crop.height).bitPattern
        )
    }

    private func updateSymbolLayerMask(_ layer: SymbolLayer, content: CGRect) {
        let radii = cornerRadii(in: bounds)
        if (listSymbol || content.contains(layer.frame)), radii.allSatisfy({ $0 == 0 }) {
            if layer.mask != nil { layer.mask = nil }
            layer.maskGeometry = nil
            return
        }
        let shape = style["corner_shape"]?.string
        let maskRect = content.offsetBy(dx: -layer.frame.minX, dy: -layer.frame.minY)
        if let prev = layer.maskGeometry, prev.rect == maskRect, prev.bounds == bounds,
           prev.radii == radii, prev.shape == shape, layer.mask != nil {
            return
        }
        var transform = CGAffineTransform(translationX: -content.minX, y: -content.minY)
        let mask: CAShapeLayer
        if let existing = layer.mask as? CAShapeLayer {
            mask = existing
        } else {
            let fresh = CAShapeLayer()
            fresh.actions = ["bounds": NSNull(), "position": NSNull(), "path": NSNull()]
            mask = fresh
        }
        mask.frame = maskRect
        mask.masksToBounds = true
        mask.path = roundedPath(in: bounds).cgPath.copy(using: &transform)
        if layer.mask !== mask { layer.mask = mask }
        layer.maskGeometry = (maskRect, bounds, radii, shape)
    }
}
#endif
