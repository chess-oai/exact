// An icon path on a node (LLP 1121 D10), drawn by ExactCore’s IconPath.
#if os(macOS)
import AppKit
#else
import UIKit
#endif
import ExactCore

extension NodeView {
    func iconPathImage(size: CGSize, crop: CGRect? = nil) -> IconImage? {
        guard let commands = props["symbolPath"] else { return nil }
        return IconPath.image(commands, viewBox: props["symbolViewBox"] ?? "", size: size, crop: crop,
                              rule: IconPath.rule(props["symbolFillRule"]))
    }
}

#if os(iOS) || os(tvOS)
private final class InkedPathKey: NSObject {
    let maskId: ObjectIdentifier
    let r: UInt64, g: UInt64, b: UInt64, a: UInt64
    let scale: UInt64
    let orientation: Int
    let cachedHash: Int

    init(mask: CGImage, r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat, scale: CGFloat, orientation: UIImage.Orientation) {
        self.maskId = ObjectIdentifier(mask)
        self.r = Double(r).bitPattern
        self.g = Double(g).bitPattern
        self.b = Double(b).bitPattern
        self.a = Double(a).bitPattern
        self.scale = Double(scale).bitPattern
        self.orientation = orientation.rawValue
        var hasher = Hasher()
        hasher.combine(maskId)
        hasher.combine(self.r); hasher.combine(self.g); hasher.combine(self.b); hasher.combine(self.a)
        hasher.combine(self.scale); hasher.combine(self.orientation)
        self.cachedHash = hasher.finalize()
    }

    override var hash: Int { cachedHash }
    override func isEqual(_ object: Any?) -> Bool {
        guard let other = object as? InkedPathKey else { return false }
        return maskId == other.maskId && r == other.r && g == other.g && b == other.b && a == other.a
            && scale == other.scale && orientation == other.orientation
    }
}

private final class InkedPathEntry: NSObject {
    let mask: CGImage
    let image: UIImage
    init(mask: CGImage, image: UIImage) { self.mask = mask; self.image = image }
}

enum InkedPathCache {
    fileprivate static let sRGB = CGColorSpace(name: CGColorSpace.sRGB)!
    fileprivate static let maxBitmapBytes = 1024 * 1024
    fileprivate static let images: NSCache<InkedPathKey, InkedPathEntry> = {
        let cache = NSCache<InkedPathKey, InkedPathEntry>()
        cache.countLimit = 256
        cache.totalCostLimit = 4 * 1024 * 1024
        return cache
    }()
    static func clear() { images.removeAllObjects() }
}

extension NodeView {
    func inkedPathImage(_ image: UIImage, color: UIColor) -> UIImage? {
        guard let mask = image.cgImage else { return nil }
        let srgb = color.cgColor.converted(to: InkedPathCache.sRGB, intent: .defaultIntent, options: nil)
        let components = srgb?.components
        let key: InkedPathKey?
        if let c = components, c.count >= 4 {
            let k = InkedPathKey(mask: mask, r: c[0], g: c[1], b: c[2], a: c[3], scale: image.scale, orientation: image.imageOrientation)
            if let entry = InkedPathCache.images.object(forKey: k), entry.mask === mask {
                return entry.image
            }
            key = k
        } else {
            key = nil
        }
        guard let ctx = CGContext(data: nil, width: mask.width, height: mask.height, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: InkedPathCache.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return nil }
        let rect = CGRect(x: 0, y: 0, width: mask.width, height: mask.height)
        ctx.clip(to: rect, mask: mask)
        ctx.setFillColor(color.cgColor); ctx.fill(rect)
        guard let out = ctx.makeImage().map({ UIImage(cgImage: $0, scale: image.scale, orientation: image.imageOrientation).withRenderingMode(.alwaysOriginal) })
        else { return nil }
        let cost = max(1, mask.width * mask.height * 4)
        if let key, cost <= InkedPathCache.maxBitmapBytes {
            InkedPathCache.images.setObject(InkedPathEntry(mask: mask, image: out), forKey: key, cost: cost)
        }
        return out
    }

    func layoutSymbol() {
        if let layer = symbolLayer { layoutSymbolLayer(layer); return }
        guard let leaf = symbolView else { return }
        let content = contentBox()
        // Set the leaf's frame only where the glyph is placed: an interim frame is a change to the image view's
        // geometry, for which UIKit sets its contents again, in every layout
        leaf.clipsToBounds = !listSymbol
        let fit = listSymbol ? "none" : style["object_fit"]?.string ?? "fill"
        var shown = image
        if props["symbolPath"] != nil {
            let box = IconPath.viewBox(props["symbolViewBox"] ?? "")
            let rect = IconPath.placed(viewBox: box, em: number("font_size", PageFacts.defaultRootFontSize), fit: fit,
                                       position: style["object_position"]?.array, in: content)
            let visible = listSymbol ? rect : rect.intersection(content)
            // Keep the full placement transform even when cover needs only a sliver of it.
            let crop = visible.isEmpty ? .zero : visible.offsetBy(dx: -rect.minX, dy: -rect.minY)
            let state = SymbolEffectState.of(leaf)
            if state.pathTemplateGeometry?.size != rect.size || state.pathTemplateGeometry?.crop != crop {
                state.pathTemplateGeometry = (rect.size, crop)
                state.pathTemplate = iconPathImage(size: rect.size, crop: crop)
            }
            shown = state.pathTemplate
            leaf.frame = visible.isEmpty ? .zero : visible
            leaf.contentMode = .scaleToFill
        } else {
            let rect = IconPath.placed(natural: image?.size ?? .zero, fit: fit,
                                       position: style["object_position"]?.array, in: content)
            leaf.frame = rect
            leaf.contentMode = .scaleAspectFit
        }
        inkSymbolView(shown)
        if (listSymbol || content.contains(leaf.frame)), cornerRadii(in: bounds).allSatisfy({ $0 == 0 }) {
            if leaf.layer.mask != nil { leaf.layer.mask = nil }; return
        }
        var transform = CGAffineTransform(translationX: -content.minX, y: -content.minY)
        let mask = CAShapeLayer()
        mask.frame = content.offsetBy(dx: -leaf.frame.minX, dy: -leaf.frame.minY)
        mask.masksToBounds = true
        mask.path = roundedPath(in: bounds).cgPath.copy(using: &transform)
        leaf.layer.mask = mask
    }
}
#endif
