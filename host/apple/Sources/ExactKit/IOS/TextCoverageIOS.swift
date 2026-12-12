// Single-colour text keeps its shape apart from its colour on UIKit: one
// 8-bit coverage mask, shared by identical paragraphs, from which each layer
// draws the glyphs in its colour (LLP 1008 §3, "UIKit text coverage").
#if os(iOS) || os(tvOS)
import UIKit

final class TextCoverage {
    let mask: CGImage
    let color: CGColor
    let drawing: TextDrawing?
    var bytes: Int { mask.bytesPerRow * mask.height }

    convenience init(_ mask: CGImage, color: CGColor) {
        self.init(mask, color: color, drawing: nil)
    }

    fileprivate convenience init(_ mask: CGImage, drawing: TextDrawing) {
        self.init(mask, color: drawing.color, drawing: drawing)
    }

    private init(_ mask: CGImage, color: CGColor, drawing: TextDrawing?) {
        self.mask = mask
        self.drawing = drawing
        // Keep each paint operation's opacity in coverage, including overlapping glyphs
        self.color = color.copy(alpha: 1) ?? color
    }

    /// Rebind a mask only after proving that its paint operations and opacity match the new glyph plan.
    func reusing(for drawing: TextDrawing) -> TextCoverage? {
        guard let previous = self.drawing, drawing.sharesCoverage(with: previous) else { return nil }
        return previous === drawing ? self : TextCoverage(mask, drawing: drawing)
    }

    /// The coverage in its colour filling `rect` of `context`, whose y axis
    /// points up: the mask's first row is the top
    func fill(_ rect: CGRect, in context: CGContext) {
        context.clip(to: rect, mask: mask)
        context.setFillColor(color)
        context.fill(rect)
    }

    /// The coverage painted in its colour as a picture, for what cannot take a
    /// layer's backing store: a CPU capture (`CoverageLayer.render(in:)`) and a
    /// context menu's lifted run, which shows part of it (`contentsRect`)
    func painted() -> CGImage? {
        let space = CGColorSpace(name: CGColorSpace.extendedLinearSRGB)!
        guard let context = CGContext(data: nil, width: mask.width, height: mask.height, bitsPerComponent: 16,
            bytesPerRow: 0, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue |
                CGBitmapInfo.floatComponents.rawValue | CGBitmapInfo.byteOrder16Little.rawValue) else { return nil }
        fill(CGRect(x: 0, y: 0, width: mask.width, height: mask.height), in: context)
        return context.makeImage()
    }
}

extension TextDrawing {
    /// Profile-only changes keep coverage when glyph paint, placement and opacity are unchanged.
    func sharesCoverage(with other: TextDrawing) -> Bool {
        guard frame == other.frame, scale == other.scale, pixelWidth == other.pixelWidth, pixelHeight == other.pixelHeight,
              smooths == other.smooths, color.alpha == other.color.alpha, positions == other.positions,
              lines.count == other.lines.count else { return false }
        return zip(lines, other.lines).allSatisfy { left, right in
            left.runs.count == right.runs.count && zip(left.runs, right.runs).allSatisfy { a, b in
                CFEqual(a.font, b.font) && a.glyphs == b.glyphs && a.positions == b.positions
            }
        }
    }

    /// Generate the displayed mask without retaining its pixels in the glyph-value cache.
    func coverage() -> TextCoverage? {
        guard pixelWidth > 0, pixelHeight > 0, pixelWidth < Int.max - 63 else { return nil }
        let width = pixelWidth, height = pixelHeight, row = (pixelWidth + 63) & ~63
        let (bytes, overflow) = row.multipliedReportingOverflow(by: height)
        guard !overflow else { return nil }
        return withScratch(bytes) { data in
            guard let context = CGContext(data: data, width: width, height: height, bitsPerComponent: 8,
                bytesPerRow: row, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue) else { return nil }
            context.translateBy(x: 0, y: CGFloat(height))
            context.scaleBy(x: scale, y: -scale)
            paint(context)
            guard let image = context.makeImage() else { return nil }
            return TextCoverage(image, drawing: self)
        }
    }
}

extension TextRasterJob {
    /// Workers finish the mask before closing their mailbox; urgent publication can still reuse a live mask first.
    func renderPrepared(node: UInt32) -> TextRasterImage? {
        let rendered = renderDiagnosed(node: node)
        guard let result = rendered, case .drawn(let drawing) = result.content else { return rendered }
        let paint = TextRenderMetrics.shared.begin()
        let coverage = drawing.coverage()
        TextRenderMetrics.shared.end(paint, kind: .coveragePaint, node: node,
            width: drawing.pixelWidth, height: drawing.pixelHeight, bytes: coverage?.bytes ?? 0)
        return coverage.map { result.replacingInk(with: .coverage($0)) } ?? result
    }
}

/// A paragraph's single-colour text with no child `UIView` (LLP 1171 D7). It
/// draws its coverage in its colour into a backing store whose format Core
/// Animation chooses for the drawing (`contentsFormat` `.automatic`): one
/// colour through an alpha mask used an A8 store on the tested iOS simulator.
/// The render server colours it in its own gamut as it composites (LLP 1008 §3).
final class CoverageLayer: InkLayer {
    private(set) var coverage: TextCoverage?
    /// Set while a row parks inside a batch: cleared if the layer is not repainted by batch end.
    var needsDeferredClear = false

    func show(_ coverage: TextCoverage) {
        needsDeferredClear = false
        let shown = self.coverage
        self.coverage = coverage
        if let shown, shown.mask === coverage.mask, CFEqual(shown.color, coverage.color), contents != nil { return }
        if contentsFormat != .automatic { contentsFormat = .automatic }
        setNeedsDisplay()
    }

    override func draw(in ctx: CGContext) {
        guard let coverage else { return }
        // The y axis up, as `fill` takes it: the mask's first row is the layer's top
        ctx.translateBy(x: 0, y: bounds.height)
        ctx.scaleBy(x: 1, y: -1)
        coverage.fill(bounds, in: ctx)
    }

    /// A CPU capture (`render(in:)`: a glass's picture, an agent's sample)
    /// draws a one-colour backing store's colour clipped to sRGB, where the
    /// render server keeps a wider gamut. Core Animation draws instead a
    /// detached layer with this one's look and the coverage painted in its
    /// colour, so the capture reads the ink and changes nothing of it; a layer
    /// that would show nothing in the capture's clip is not painted.
    override func render(in ctx: CGContext) {
        guard let coverage, !isHidden, opacity > 0, reaches(ctx) else { return }
        let paint = TextRenderMetrics.shared.begin()
        guard let picture = coverage.painted() else { return }
        TextRenderMetrics.shared.end(paint, kind: .capturePaint, width: picture.width, height: picture.height,
            bytes: picture.bytesPerRow * picture.height)
        let stand = CALayer()
        stand.frame = bounds
        (stand.contents, stand.contentsScale, stand.opacity) = (picture, contentsScale, opacity)
        (stand.shadowColor, stand.shadowOpacity, stand.shadowOffset, stand.shadowRadius, stand.shadowPath) =
            (shadowColor, shadowOpacity, shadowOffset, shadowRadius, shadowPath)
        stand.mask = mask?.valueCopy()
        stand.render(in: ctx)
    }

    /// Whether the layer can draw within `ctx`'s clip, its shadow included. A
    /// shadow's blur leaves nothing a pixel shows past three of its radii; its
    /// reach is bounded in the layer's space and in device space, since Core
    /// Graphics casts a shadow in device space whatever the transform.
    private func reaches(_ ctx: CGContext) -> Bool {
        let clip = ctx.boundingBoxOfClipPath
        guard shadowOpacity > 0 else { return clip.intersects(bounds) }
        let dx = abs(shadowOffset.width) + 3 * shadowRadius, dy = abs(shadowOffset.height) + 3 * shadowRadius
        return clip.intersects(bounds.insetBy(dx: -dx, dy: -dy))
            || ctx.convertToDeviceSpace(clip).intersects(ctx.convertToDeviceSpace(bounds).insetBy(dx: -dx, dy: -dy))
    }

    /// A cleared layer keeps no store, though a draw was asked of it before it was cleared
    override func display() {
        if coverage == nil { contents = nil } else { super.display() }
    }

    func clear() {
        needsDeferredClear = false
        coverage = nil
        if contents != nil { contents = nil }
    }
}

extension CoverageLayer: DrawnContents {
    func drawingCopy() -> CALayer {
        let copy = CoverageLayer()
        if let coverage { copy.show(coverage) }
        return copy
    }

    var drawingInputs: [AnyObject] { coverage.map { [$0.mask, $0.color] } ?? [] }
}

/// The text's UIKit box and the layers that clip and dissolve its ink and cast.
final class TextBoxView: UIView {
    override class var layerClass: AnyClass { TextBoxLayer.self }
    let lines = InkLayer()
    let inks = InkLayer()
    var box: TextBoxLayer { layer as! TextBoxLayer }

    init() {
        super.init(frame: .zero)
        isUserInteractionEnabled = false
        layer.addSublayer(lines)
        lines.addSublayer(inks)
        box.lines = lines
        box.inks = inks
        box.anchorPoint = .zero
        lines.anchorPoint = .zero
        inks.anchorPoint = .zero
    }

    required init?(coder: NSCoder) { nil }
}
#endif
