#if os(iOS)
import UIKit
import XCTest
import CoreText
import Metal
@testable import ExactKit
@testable import ExactImages

final class ProfiledCoverageIOSTests: XCTestCase {
    private let space = CGColorSpace(name: CGColorSpace.extendedLinearSRGB)!

    func testDrawnCoverageKeepsProfileAndPremultipliedAlphaAtEveryPixel() throws {
        let width = 24, height = 4
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue))
        let alpha: [CGFloat] = [0, 0.25, 0.5, 0.75, 1, 0.5]
        for (index, value) in alpha.enumerated() {
            context.setFillColor(gray: 1, alpha: value)
            context.fill(CGRect(x: index * 4, y: 0, width: 4, height: height))
        }
        context.setFillColor(gray: 1, alpha: 0.5)
        context.fill(CGRect(x: 20, y: 0, width: 4, height: height))
        let image = try XCTUnwrap(context.makeImage())
        let colors = [
            CGColor(gray: 0.4, alpha: 0.5),
            CGColor(colorSpace: CGColorSpaceCreateDeviceCMYK(), components: [0.2, 0.8, 0.1, 0.1, 0.5])!,
            CGColor(colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!, components: [1, 0, 0, 0.5])!,
            CGColor(colorSpace: CGColorSpace(name: CGColorSpace.displayP3)!, components: [1, 0, 0, 0.5])!,
            CGColor(colorSpace: CGColorSpace(name: CGColorSpace.displayP3)!, components: [0, 1, 0, 1])!,
            CGColor(colorSpace: CGColorSpace(name: CGColorSpace.adobeRGB1998)!, components: [0, 1, 0, 1])!,
            CGColor(colorSpace: space, components: [1.225, -0.042, -0.0196, 1])!
        ]
        for color in colors {
            let coverage = TextCoverage(image, color: color)
            let layer = CoverageLayer()
            layer.frame = CGRect(x: 0, y: 0, width: width, height: height)
            layer.show(coverage)
            layer.displayIfNeeded()
            XCTAssertNotNil(layer.contents, "drawn")
            XCTAssertNil(layer.delegate)
            let expected = try XCTUnwrap(coverage.color.converted(to: space, intent: .relativeColorimetric, options: nil)?.components)
            let pixels = try read(layer, width: width, height: height)
            for y in 0..<height {
                for x in 0..<width {
                    let a = x < 20 ? alpha[x / 4] : 0.75
                    let offset = (y * width + x) * 4
                    for channel in 0..<4 {
                        let want = channel == 3 ? a : expected[channel] * a
                        XCTAssertEqual(Double(pixels[offset + channel]), Double(want), accuracy: 0.008,
                            "profile \(color.colorSpace?.name as Any), pixel \(x),\(y), channel \(channel)")
                    }
                }
            }
            let baked = try XCTUnwrap(coverage.painted())
            let copied = CALayer()
            copied.bounds = layer.bounds
            copied.contents = baked
            let copyPixels = try read(copied, width: width, height: height)
            XCTAssertLessThan(zip(pixels, copyPixels).map { abs($0 - $1) }.max() ?? 1, 0.008, "a copy's painted coverage matches the drawing at every pixel")
        }
        // A capture applies the layer's own opacity and visibility, as Core Animation does
        let layer = CoverageLayer()
        layer.frame = CGRect(x: 0, y: 0, width: width, height: height)
        layer.show(TextCoverage(image, color: colors[6]))
        let opaque = try read(layer, width: width, height: height)
        layer.opacity = 0.5
        let faded = try read(layer, width: width, height: height)
        XCTAssertLessThan(zip(opaque, faded).map { abs($0 / 2 - $1) }.max() ?? 1, 0.008, "at half its opacity")
        layer.isHidden = true
        XCTAssertEqual(try read(layer, width: width, height: height).map(abs).max(), 0, "hidden")
    }

    func testPaintedCoverageKeepsAsymmetricCoverageOrientation() throws {
        let width = 17, height = 13
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue))
        context.setFillColor(gray: 1, alpha: 0.5)
        context.fill(CGRect(x: 2, y: 1, width: 5, height: 3))
        context.setFillColor(gray: 1, alpha: 1)
        context.fill(CGRect(x: 11, y: 7, width: 4, height: 5))
        let color = CGColor(colorSpace: CGColorSpace(name: CGColorSpace.displayP3)!, components: [1, 0, 0, 0.5])!
        let coverage = TextCoverage(try XCTUnwrap(context.makeImage()), color: color)
        let layer = CoverageLayer()
        layer.bounds = CGRect(x: 0, y: 0, width: width, height: height)
        layer.show(coverage)
        layer.displayIfNeeded()
        let live = try read(layer, width: width, height: height)
        let copy = CALayer()
        copy.bounds = layer.bounds
        copy.contents = try XCTUnwrap(coverage.painted())
        let captured = try read(copy, width: width, height: height)
        XCTAssertLessThan(zip(live, captured).map { abs($0 - $1) }.max() ?? 1, 0.008)
        XCTAssertNotEqual(Array(live.prefix(width * 3 * 4)), Array(live.suffix(width * 3 * 4)), "the fixture is asymmetric")
    }

    /// A capture draws the layer as Core Animation does, from its coverage in its colour: the colour kept beside a
    /// shadow cast to its right, and none of it where a mask (a context menu's cutout) hides it
    func testACaptureCastsTheShadowAndTakesTheMaskInTheColoursOwnGamut() throws {
        let side = 16
        let context = try XCTUnwrap(CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue))
        context.setFillColor(gray: 1, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: side / 2, height: side))
        let color = CGColor(colorSpace: CGColorSpace(name: CGColorSpace.displayP3)!, components: [1, 0, 0, 1])!
        let expected = try XCTUnwrap(color.converted(to: space, intent: .relativeColorimetric, options: nil)?.components)
        let parent = CALayer(), layer = CoverageLayer()
        parent.frame = CGRect(x: 0, y: 0, width: side, height: side)
        layer.frame = parent.bounds
        parent.addSublayer(layer)
        layer.show(TextCoverage(try XCTUnwrap(context.makeImage()), color: color))
        layer.shadowColor = CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1)
        layer.shadowOpacity = 1
        layer.shadowRadius = 0
        layer.shadowOffset = CGSize(width: side / 2, height: 0)
        func at(_ pixels: [Float], x: Int) -> [Float] { let i = (side / 2 * side + x) * 4; return Array(pixels[i..<i + 4]) }
        let shadowed = try read(parent, width: side, height: side)
        for channel in 0..<3 {
            XCTAssertEqual(Double(at(shadowed, x: 4)[channel]), Double(expected[channel]), accuracy: 0.01, "the colour beside its shadow")
        }
        XCTAssertEqual(at(shadowed, x: 12), [0, 0, 1, 1], "the shadow")
        layer.shadowOpacity = 0
        let cutout = CALayer()
        cutout.frame = CGRect(x: 0, y: 0, width: side / 4, height: side)
        cutout.backgroundColor = CGColor(gray: 0, alpha: 1)
        layer.mask = cutout
        let cut = try read(parent, width: side, height: side)
        XCTAssertEqual(Double(at(cut, x: 2)[0]), Double(expected[0]), accuracy: 0.01, "the colour the mask shows")
        XCTAssertEqual(at(cut, x: 6), [0, 0, 0, 0], "none where the mask hides it")
    }

    /// A capture reads the ink and changes nothing of it, and paints only the layers it can show: in a one-pixel
    /// capture, the paragraph over the pixel and one whose shadow reaches it, not one elsewhere, a hidden one or a
    /// transparent one
    func testACaptureChangesNothingAndPaintsOnlyWhatItCanShow() throws {
        let side = 8
        let context = try XCTUnwrap(CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue))
        context.setFillColor(gray: 1, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: side, height: side))
        let mask = try XCTUnwrap(context.makeImage())
        let parent = CALayer()
        parent.frame = CGRect(x: 0, y: 0, width: 100, height: 20)
        func ink(at x: CGFloat, _ configure: (CoverageLayer) -> Void = { _ in }) -> CoverageLayer {
            let layer = CoverageLayer()
            layer.frame = CGRect(x: x, y: 0, width: CGFloat(side), height: CGFloat(side))
            layer.show(TextCoverage(mask, color: CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)))
            configure(layer)
            layer.displayIfNeeded()
            parent.addSublayer(layer)
            return layer
        }
        let over = ink(at: 0)
        _ = ink(at: 50)
        _ = ink(at: 30) { $0.shadowOpacity = 1; $0.shadowRadius = 0; $0.shadowOffset = CGSize(width: -29, height: 0) }
        _ = ink(at: 0) { $0.isHidden = true }
        _ = ink(at: 0) { $0.opacity = 0 }
        let pixel = try XCTUnwrap(CGContext(data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        pixel.translateBy(x: -1, y: -4)
        var changes = 0
        let observation = over.observe(\.contents) { _, _ in changes += 1 }
        defer { observation.invalidate() }
        let store = over.contents as AnyObject?
        TextRenderMetrics.shared.start()
        parent.render(in: pixel)
        TextRenderMetrics.shared.stop()
        let rows = TextRenderMetrics.shared.snapshot(origin: 0)["rows"] as? [[Any]] ?? []
        let paints = rows.filter { $0[2] as? Int == TextRenderMetrics.Kind.capturePaint.rawValue }.count
        XCTAssertEqual(paints, 2, "the paragraph over the pixel and the one whose shadow reaches it")
        XCTAssertEqual(changes, 0, "the ink's contents never set")
        XCTAssertTrue(over.contents as AnyObject? === store, "its store kept")
    }

    /// A one-pixel capture shows what a whole one does at every pixel of a row its shadow crosses, under a parent
    /// scaled down: Core Graphics casts the shadow in device space, farther than the layer's space measures it
    func testAOnePixelCaptureShowsAShadowUnderAScaledParentAsAWholeOneDoes() throws {
        let width = 100, height = 20, row = 10
        let context = try XCTUnwrap(CGContext(data: nil, width: 40, height: 8, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue))
        context.setFillColor(gray: 1, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: 40, height: 8))
        let root = CALayer(), scaled = CALayer(), layer = CoverageLayer()
        root.frame = CGRect(x: 0, y: 0, width: width, height: height)
        (scaled.anchorPoint, scaled.bounds, scaled.position) = (.zero, CGRect(x: 0, y: 0, width: 4 * width, height: height), .zero)
        scaled.transform = CATransform3DMakeScale(0.25, 1, 1)
        layer.frame = CGRect(x: 0, y: 6, width: 40, height: 8)
        layer.show(TextCoverage(try XCTUnwrap(context.makeImage()), color: CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)))
        (layer.shadowColor, layer.shadowOpacity, layer.shadowOffset, layer.shadowRadius) =
            (CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1), 1, CGSize(width: 40, height: 0), 8)
        root.addSublayer(scaled)
        scaled.addSublayer(layer)
        func capture(x: Int, y: Int, width: Int, height: Int) throws -> [UInt8] {
            let ctx = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            ctx.translateBy(x: CGFloat(-x), y: CGFloat(-y))
            root.render(in: ctx)
            return Array(UnsafeBufferPointer(start: try XCTUnwrap(ctx.data).assumingMemoryBound(to: UInt8.self), count: width * height * 4))
        }
        let whole = try capture(x: 0, y: 0, width: width, height: height)
        var shadowed = 0
        for x in 0..<width {
            let i = ((height - 1 - row) * width + x) * 4
            if whole[i + 3] > 0, whole[i + 2] > whole[i] { shadowed += 1 }
            XCTAssertEqual(Double(try capture(x: x, y: row, width: 1, height: 1)[3]), Double(whole[i + 3]), accuracy: 1, "alpha at \(x)")
        }
        XCTAssertGreaterThan(shadowed, 0, "the row crosses the shadow")
    }

    func testTheRendererColoursTheStoreInTheColoursOwnGamut() throws {
        let side = 64
        let context = try XCTUnwrap(CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue))
        context.setFillColor(gray: 1, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: side, height: side))
        let mask = try XCTUnwrap(context.makeImage())
        let colors = [
            CGColor(colorSpace: CGColorSpace(name: CGColorSpace.displayP3)!, components: [1, 0, 0, 1])!,
            CGColor(colorSpace: CGColorSpace(name: CGColorSpace.adobeRGB1998)!, components: [0, 1, 0, 1])!,
            CGColor(colorSpace: CGColorSpace(name: CGColorSpace.extendedSRGB)!, components: [1.2, 0, 0, 1])!
        ]
        for color in colors {
            let layer = CoverageLayer()
            layer.frame = CGRect(x: 0, y: 0, width: side, height: side)
            layer.show(TextCoverage(mask, color: color))
            layer.displayIfNeeded()
            XCTAssertNotNil(layer.contents, "drawn")
            let expected = try XCTUnwrap(color.converted(to: space, intent: .relativeColorimetric, options: nil)?.components)
            let pixels = try composited(layer, width: side, height: side)
            let centre = (side / 2 * side + side / 2) * 4
            for channel in 0..<4 {
                XCTAssertEqual(Double(pixels[centre + channel]), Double(expected[channel]), accuracy: 0.01,
                    "profile \(color.colorSpace?.name as Any), channel \(channel)")
            }
        }
    }

    func testACopyDrawsTheSameCoverageIntoAStoreOfItsOwn() throws {
        let side = 64
        let context = try XCTUnwrap(CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue))
        context.setFillColor(gray: 1, alpha: 0.5)
        context.fill(CGRect(x: 4, y: 40, width: 30, height: 20))
        context.setFillColor(gray: 1, alpha: 1)
        context.fill(CGRect(x: 36, y: 4, width: 24, height: 12))
        let layer = CoverageLayer()
        layer.frame = CGRect(x: 0, y: 0, width: side, height: side)
        layer.show(TextCoverage(try XCTUnwrap(context.makeImage()),
            color: CGColor(colorSpace: CGColorSpace(name: CGColorSpace.displayP3)!, components: [1, 0, 0, 1])!))
        layer.displayIfNeeded()
        let copy = try XCTUnwrap(layer.valueCopy() as? CoverageLayer, "a coverage layer's copy draws")
        XCTAssertTrue(copy.coverage === layer.coverage, "the same coverage")
        copy.displayIfNeeded()
        XCTAssertNotNil(copy.contents)
        XCTAssertFalse((copy.contents as AnyObject?) === (layer.contents as AnyObject?), "into a store of its own")
        let original = try composited(layer, width: side, height: side), copied = try composited(copy, width: side, height: side)
        XCTAssertLessThan(zip(original, copied).map { abs($0 - $1) }.max() ?? 1, 0.004, "composited alike")
    }

    func testProfileOnlyPublicationReusesCoverageAndAlphaChangesReplaceIt() throws {
        let presenter = Presenter()
        defer { presenter.reset() }
        presenter.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "props": ["text": "Ink"]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 80, "h": 30]
        ]))
        let node = try XCTUnwrap(presenter.views[1])
        let key = TextRasterKey(spec: node.paragraphSpec(), size: node.bounds.size, box: node.paragraphBox(), scale: 3)
        let frame = CGRect(x: 0, y: 0, width: CGFloat(49) / 3, height: 20)
        func publish(_ color: CGColor, text: String = "HH") throws -> CGImage {
            let drawing = TextDrawing(text, color: color, baseline: 15, frame: frame, scale: 3)
            node.textRasterKey = key; node.textRasterReady = false
            node.showTextRaster(TextRasterImage(drawing, covered: node.bounds), for: key)
            return try XCTUnwrap((node.textRasterLayer as? CoverageLayer)?.coverage?.mask)
        }
        let srgb = CGColor(colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!, components: [1, 0, 0, 0.5])!
        let p3 = CGColor(colorSpace: CGColorSpace(name: CGColorSpace.displayP3)!, components: [1, 0, 0, 0.5])!
        let first = try publish(srgb)
        XCTAssertTrue(try publish(p3) === first, "profile and RGB components do not change coverage")
        let opaque = try publish(p3.copy(alpha: 1)!)
        XCTAssertFalse(opaque === first, "opacity changes each glyph's coverage")
        XCTAssertFalse(try publish(p3.copy(alpha: 1)!, text: "WW") === opaque, "glyph changes invalidate coverage")

        let line = CTLineCreateWithAttributedString(NSAttributedString(string: "H", attributes: [.font: UIFont.systemFont(ofSize: 16)]))
        let exact = TextDrawing([try XCTUnwrap(MeasuredGlyphs.Line(line, origin: 0))], at: [CGPoint(x: 0, y: 15)],
            frame: frame, scale: 3, color: p3, smooths: true, pixels: CGSize(width: 49, height: 60))
        XCTAssertEqual(try XCTUnwrap(exact.coverage()).mask.width, 49, "integer raster extents survive point conversion")
    }

    func testLaterAuthoredChildrenStayAboveTheCoverageView() throws {
        let presenter = Presenter()
        defer { presenter.reset() }
        presenter.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "props": ["text": "Ink"]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 80, "h": 30]
        ]))
        let node = try XCTUnwrap(presenter.views[1])
        let key = TextRasterKey(spec: node.paragraphSpec(), size: node.bounds.size, box: node.paragraphBox(), scale: 1)
        node.textRasterKey = key; node.textRasterReady = false
        node.showTextRaster(TextRasterImage(TextDrawing("HH", color: UIColor.red.cgColor, baseline: 15, frame: node.bounds), covered: node.bounds), for: key)
        let ink = try XCTUnwrap(node.textLayer)
        XCTAssertTrue(node.subviews.isEmpty, "bare coverage layer adds no child UIView")
        presenter.apply(wireBatch([
            ["op": "create", "id": 2, "kind": "view"], ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]]
        ]))
        let first = try XCTUnwrap(presenter.views[2]), second = try XCTUnwrap(presenter.views[3])
        XCTAssertEqual(node.subviews, [first, second])
        let layers = try XCTUnwrap(node.layer.sublayers)
        XCTAssertLessThan(try XCTUnwrap(layers.firstIndex(of: ink)), try XCTUnwrap(layers.firstIndex(of: first.layer)))
        presenter.apply(wireBatch([["op": "children", "id": 1, "ids": [3, 2]]]))
        let reorderedLayers = try XCTUnwrap(node.layer.sublayers)
        XCTAssertLessThan(try XCTUnwrap(reorderedLayers.firstIndex(of: ink)), try XCTUnwrap(reorderedLayers.firstIndex(of: second.layer)))
        XCTAssertTrue(node.subviews.first === second)
        XCTAssertTrue(node.subviews.last === first)
    }

    func testExactHostsPlainAndDecoratedP3CoverageAsUIKitChildren() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "coverage text needs a hosted UIKit hierarchy") }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIViewController()
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        window.makeKeyAndVisible()
        let session = ExactApp.shared.makeSession(label: "profiled-coverage")
        defer { window.isHidden = true; session.destroy() }
        let presenter = session.presenter
        presenter.viewport.frame = window.bounds
        window.rootViewController!.view.addSubview(presenter.viewport)
        let color: [String: Any] = ["cs": [["s": "display-p3", "v": [1.0, 0.0, 0.0, 0.5]]], "c": [255.0, 0.0, 0.0, 128.0]]
        presenter.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Plain P3"], "style": ["font_size": 32.0, "text_color": color]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Underlined P3"], "style": ["font_size": 32.0, "text_color": color, "text_decoration_line": "underline"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 340.0, "h": 70.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 100.0, "w": 340.0, "h": 70.0]
        ]))
        let nodes = [2, 3].compactMap { presenter.views[UInt32($0)] }
        presenter.textRasters.ensureUrgent(nodes)
        presenter.textRasters.settleVisible(nodes)
        for node in nodes {
            let ink = try XCTUnwrap(node.textRasterLayer as? CoverageLayer)
            // Bare layer directly in the paragraph's own layer, with no child UIView or text box
            XCTAssertTrue(ink.superlayer === node.layer)
            XCTAssertNil(node.textView)
            XCTAssertTrue(node.subviews.isEmpty)
            XCTAssertNil(node.specs?.rasterView)
            let coverage = try XCTUnwrap(ink.coverage)
            XCTAssertEqual(coverage.mask.bitsPerPixel, 8)
            XCTAssertEqual(coverage.color.alpha, 1)
            XCTAssertEqual(coverage.color, TextEngine.color(node.paragraphSpec().color).cgColor.copy(alpha: 1))
            let width = coverage.mask.width, height = coverage.mask.height
            let pixels = try read(ink, width: width, height: height)
            let maximumAlpha = stride(from: 3, to: pixels.count, by: 4).map { pixels[$0] }.max() ?? 0
            XCTAssertEqual(maximumAlpha, 0.5, accuracy: 0.015, "opacity is in coverage once")
            XCTAssertGreaterThan(stride(from: 0, to: pixels.count, by: 4).map { pixels[$0] }.max() ?? 0, 0.60,
                "half-opacity P3 red retains its extended-linear red component")
        }
        guard case .coverage? = presenter.views[3]?.textRaster else { return XCTFail("CoreText decorations stay in coverage") }
    }

    func testIdenticalParagraphsShareOnlyLiveCoverageAcrossBatches() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "coverage sharing needs a hosted UIKit hierarchy") }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIViewController()
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        for warmed in [false, true] {
            let session = ExactApp.shared.makeSession(label: "coverage-sharing")
            defer { session.presenter.viewport.removeFromSuperview(); session.destroy() }
            let presenter = session.presenter
            presenter.viewport.frame = window.bounds
            window.rootViewController!.view.addSubview(presenter.viewport)
            presenter.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view"], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0]
            ]))
            let style: [String: Any] = ["font_size": 16.0, "line_height": "24px", "text_color": [26, 51, 153, 128]]
            func operations(_ range: Range<Int>) -> [[String: Any]] {
                range.flatMap { index in [
                    ["op": "create", "id": index + 2, "kind": "text", "props": ["text": "Repeated label"], "style": style],
                    ["op": "frame", "id": index + 2, "x": 0.0, "y": Double(index) * 24, "w": 340.0, "h": 24.0]
                ] }
            }
            if warmed {
                TextRenderMetrics.shared.start()
                defer { TextRenderMetrics.shared.stop() }
                // Below the port, so a worker paints it: a batch paints the new
                // words that show in its own frame, on the main thread.
                let below: [String: Any] = ["op": "frame", "id": 2, "x": 0.0, "y": 900.0, "w": 340.0, "h": 24.0]
                presenter.apply(wireBatch(operations(0..<1) + [below, ["op": "children", "id": 1, "ids": [2]]]))
                presenter.textRasters.settleVisible([try XCTUnwrap(presenter.views[2])])
                TextRenderMetrics.shared.stop()
                let spans = try XCTUnwrap(TextRenderMetrics.shared.snapshot(origin: 0)["rows"] as? [[Any]])
                let paints = spans.filter { ($0[2] as? Int) == TextRenderMetrics.Kind.coveragePaint.rawValue && ($0[3] as? UInt32) == 2 }
                XCTAssertEqual(paints.count, 1)
                XCTAssertEqual(paints.first?[4] as? Bool, false, "the worker carries its painted mask through settlement; publication does not repaint it")
            }
            // The warmed paragraph moves into the port, above the rest.
            let warmedInPlace: [String: Any] = ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 340.0, "h": 24.0]
            let rest = warmed ? [warmedInPlace] + operations(1..<20) : operations(0..<20)
            presenter.apply(wireBatch(rest + [["op": "children", "id": 1, "ids": Array(2..<22)]]))
            let nodes = (2..<22).compactMap { presenter.views[UInt32($0)] }
            presenter.textRasters.ensureUrgent(nodes)
            presenter.textRasters.settleVisible(nodes)
            weak var displayed: TextCoverage?
            var cachedDrawing: TextDrawing?
            try autoreleasepool {
                let layers = try nodes.map { try XCTUnwrap($0.textRasterLayer as? CoverageLayer) }
                let first = try XCTUnwrap(layers.first?.coverage)
                displayed = first
                guard case .drawn(let drawing)? = nodes.first?.textRaster else { return XCTFail("plain text keeps reusable glyph values") }
                cachedDrawing = drawing
                XCTAssertTrue(layers.allSatisfy { $0.coverage?.mask === first.mask }, "identical paragraphs share in a cold batch and after priming")
                let pixels = try read(try XCTUnwrap(layers.first), width: first.mask.width, height: first.mask.height)
                XCTAssertEqual(stride(from: 3, to: pixels.count, by: 4).map { pixels[$0] }.max() ?? 0, 128.0 / 255, accuracy: 0.015)
                for node in nodes { node.dropTextRaster() }
            }
            XCTAssertNotNil(cachedDrawing, "glyph values remain cached")
            XCTAssertNil(displayed, "the glyph cache does not retain a displayed coverage image")
        }
    }

    func testPublicationTakesThePreparedMaskWithoutTheRecorder() throws {
        let presenter = Presenter()
        defer { presenter.reset() }
        presenter.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "props": ["text": "Prepared mask"]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 30]
        ]))
        let node = try XCTUnwrap(presenter.views[1])
        let key = TextRasterKey(spec: node.paragraphSpec(), size: node.bounds.size, box: node.paragraphBox(), scale: 3)
        let engine = TextEngine(resolve: { _ in nil })
        _ = engine.paragraph(key.spec, width: key.box.width)
        let geometry = try XCTUnwrap(engine.measuredBreaks(key.spec, width: key.box.width))
        let job = TextRasterJob(source: engine.attributed(key.spec), ranges: geometry.ranges, baselines: geometry.baselines,
            flush: 0, box: key.box, size: key.size, scale: key.scale)
        let result = try XCTUnwrap(job.renderPrepared(node: 1))
        guard case .coverage(let prepared) = result.content else { return XCTFail("the result owns its prepared mask and glyph values together") }
        node.textRasterKey = key; node.textRasterReady = false
        node.showTextRaster(result, for: key)
        XCTAssertTrue((node.textRasterLayer as? CoverageLayer)?.coverage === prepared)
        node.textRasterReady = false
        if let drawing = result.drawing {
            let other = TextDrawing(drawing.lines, at: drawing.positions, frame: drawing.frame, scale: drawing.scale,
                color: UIColor.blue.cgColor, smooths: drawing.smooths)
            node.showTextRaster(TextRasterImage(other, covered: key.box), for: key)
            XCTAssertTrue((node.textRasterLayer as? CoverageLayer)?.coverage?.mask === prepared.mask)
        } else { XCTFail("plain text prepares reusable glyph values") }
    }

    func testDrawnCoverageMatchesProfiledReferenceInWindowSnapshot() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "drawn coverage needs a hosted window snapshot") }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIViewController()
        window.frame = scene.screen.bounds
        let root = try XCTUnwrap(window.rootViewController?.view)
        root.backgroundColor = .white
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        let colors: [[CGFloat]] = [[0.6, 0.4, 0.2], [0.4, 0.6, 0.7]]
        var centers: [CGPoint] = []
        for (index, components) in colors.enumerated() {
            for (opacity, alpha) in [CGFloat(1), 0.5].enumerated() {
                let y = CGFloat(100 + (index * 2 + opacity) * 40)
                let color = try XCTUnwrap(CGColor(colorSpace: CGColorSpace(name: CGColorSpace.displayP3)!, components: components + [alpha]))
                let context = try XCTUnwrap(CGContext(data: nil, width: 16, height: 16, bitsPerComponent: 8, bytesPerRow: 0,
                    space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue))
                context.setFillColor(gray: 1, alpha: alpha)
                context.fill(CGRect(x: 0, y: 0, width: 16, height: 16))
                let coverageLayer = CoverageLayer()
                coverageLayer.frame = CGRect(x: 20, y: y, width: 16, height: 16)
                coverageLayer.show(TextCoverage(try XCTUnwrap(context.makeImage()), color: color))
                let reference = UIView(frame: CGRect(x: 60, y: y, width: 16, height: 16))
                reference.backgroundColor = UIColor(cgColor: color)
                let unprofiled = UIView(frame: CGRect(x: 100, y: y, width: 16, height: 16))
                unprofiled.backgroundColor = UIColor(red: components[0], green: components[1], blue: components[2], alpha: alpha)
                root.layer.addSublayer(coverageLayer)
                for view in [reference, unprofiled] { root.addSubview(view) }
                centers.append(CGPoint(x: 28, y: y + 8))
            }
        }
        window.layoutIfNeeded()
        let format = UIGraphicsImageRendererFormat()
        format.preferredRange = .extended
        format.scale = 1
        for _ in 0..<20 {
            var captured = false
            let snapshot = UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { _ in
                captured = window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
            }
            XCTAssertTrue(captured)
            let image = try XCTUnwrap(snapshot.cgImage)
            for center in centers {
                let actual = try pixel(image, at: center)
                let reference = try pixel(image, at: CGPoint(x: center.x + 40, y: center.y))
                let unprofiled = try pixel(image, at: CGPoint(x: center.x + 80, y: center.y))
                XCTAssertLessThan(zip(actual, reference).map { abs($0 - $1) }.max() ?? 1, 0.008)
                XCTAssertGreaterThan(zip(reference.prefix(3), unprofiled.prefix(3)).map { abs($0 - $1) }.max() ?? 0, 0.01,
                    "the snapshot must distinguish P3 components from the same numerical sRGB components")
            }
        }
    }

    func testAuthoredP3PrimariesMatchUILabelInWindowSnapshots() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "P3 text needs a hosted window snapshot") }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIViewController()
        window.frame = scene.screen.bounds
        let root = try XCTUnwrap(window.rootViewController?.view)
        root.backgroundColor = .black
        window.makeKeyAndVisible()
        let session = ExactApp.shared.makeSession(label: "p3-window-oracle")
        defer { window.isHidden = true; session.destroy() }
        let presenter = session.presenter
        presenter.viewport.frame = window.bounds
        root.addSubview(presenter.viewport)
        var operations: [[String: Any]] = []
        for channel in 0..<3 {
            var components = [CGFloat](repeating: 0, count: 3)
            components[channel] = 1
            let color: [String: Any] = ["cs": [["s": "display-p3", "v": components + [1]]], "c": components.map { $0 * 255 } + [255]]
            operations += [
                ["op": "create", "id": channel + 1, "kind": "text", "props": ["text": "█"],
                 "style": ["font_size": 48.0, "line_height": "64px", "text_color": color]],
                ["op": "frame", "id": channel + 1, "x": 20.0, "y": Double(100 + channel * 80), "w": 64.0, "h": 64.0]
            ]
            let label = UILabel(frame: CGRect(x: 140, y: 100 + channel * 80, width: 64, height: 64))
            label.font = UIFont.systemFont(ofSize: 48)
            label.text = "█"
            label.textColor = UIColor(cgColor: CGColor(colorSpace: CGColorSpace(name: CGColorSpace.displayP3)!, components: components + [1])!)
            root.addSubview(label)
        }
        presenter.apply(wireBatch(operations + [["op": "roots", "ids": [1, 2, 3]]]))
        let nodes = (1...3).compactMap { presenter.views[UInt32($0)] }
        XCTAssertEqual(nodes.count, 3)
        presenter.textRasters.ensureUrgent(nodes)
        presenter.textRasters.settleVisible(nodes)
        for (channel, node) in nodes.enumerated() {
            let coverage = try XCTUnwrap((node.textRasterLayer as? CoverageLayer)?.coverage)
            var components = [CGFloat](repeating: 0, count: 3)
            components[channel] = 1
            let authored = try XCTUnwrap(CGColor(colorSpace: CGColorSpace(name: CGColorSpace.displayP3)!, components: components + [1]))
            let expected = try XCTUnwrap(authored.converted(to: space, intent: .relativeColorimetric, options: nil)?.components)
            let actual = try XCTUnwrap(coverage.color.converted(to: space, intent: .relativeColorimetric, options: nil)?.components)
            for (value, reference) in zip(actual, expected) { XCTAssertEqual(value, reference, accuracy: 0.0001) }
        }
        window.layoutIfNeeded()
        let format = UIGraphicsImageRendererFormat()
        format.preferredRange = .extended
        format.scale = 1
        for _ in 0..<20 {
            var captured = false
            let snapshot = UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { _ in
                captured = window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
            }
            XCTAssertTrue(captured)
            let image = try XCTUnwrap(snapshot.cgImage)
            for channel in 0..<3 {
                let actual = try maximum(image, in: CGRect(x: 20, y: 100 + channel * 80, width: 64, height: 64), channel: channel)
                let reference = try maximum(image, in: CGRect(x: 140, y: 100 + channel * 80, width: 64, height: 64), channel: channel)
                XCTAssertGreaterThan(reference, 0.8, "the native full-block glyph must be visible")
                XCTAssertEqual(actual, reference, accuracy: 0.01, "authored P3 text matches UILabel through the same window capture")
            }
        }
    }

    private func maximum(_ image: CGImage, in rect: CGRect, channel: Int) throws -> Float {
        let sample = try XCTUnwrap(image.cropping(to: rect))
        let context = try XCTUnwrap(CGContext(data: nil, width: sample.width, height: sample.height, bitsPerComponent: 32,
            bytesPerRow: sample.width * 16, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue |
                CGBitmapInfo.floatComponents.rawValue | CGBitmapInfo.byteOrder32Little.rawValue))
        context.draw(sample, in: CGRect(x: 0, y: 0, width: sample.width, height: sample.height))
        let data = context.data!.assumingMemoryBound(to: Float.self)
        return stride(from: channel, to: sample.width * sample.height * 4, by: 4).map { data[$0] }.max() ?? 0
    }

    private func pixel(_ image: CGImage, at point: CGPoint) throws -> [Float] {
        let sample = try XCTUnwrap(image.cropping(to: CGRect(x: point.x, y: point.y, width: 1, height: 1)))
        let context = try XCTUnwrap(CGContext(data: nil, width: 1, height: 1, bitsPerComponent: 32, bytesPerRow: 16,
            space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue |
                CGBitmapInfo.floatComponents.rawValue | CGBitmapInfo.byteOrder32Little.rawValue))
        context.draw(sample, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        return Array(UnsafeBufferPointer(start: context.data!.assumingMemoryBound(to: Float.self), count: 4))
    }

    /// The layer as Core Animation's renderer composites it, the renderer the
    /// render server runs, in extended linear sRGB
    private func composited(_ layer: CALayer, width: Int, height: Int) throws -> [Float] {
        let device = try XCTUnwrap(MTLCreateSystemDefaultDevice())
        let queue = try XCTUnwrap(device.makeCommandQueue())
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .rgba16Float, width: width, height: height, mipmapped: false)
        descriptor.usage = [.renderTarget, .shaderRead]
        descriptor.storageMode = .shared
        let texture = try XCTUnwrap(device.makeTexture(descriptor: descriptor))
        let renderer = CARenderer(mtlTexture: texture, options: [kCARendererColorSpace: space, kCARendererMetalCommandQueue: queue])
        // The renderer receives the tree at the commit after it takes the layer
        CATransaction.begin()
        renderer.layer = layer
        renderer.bounds = layer.bounds
        CATransaction.commit()
        CATransaction.flush()
        renderer.beginFrame(atTime: CACurrentMediaTime(), timeStamp: nil)
        renderer.addUpdate(renderer.bounds)
        renderer.render()
        renderer.endFrame()
        // Wait for the renderer's commands: the queue runs an empty buffer after them
        let fence = try XCTUnwrap(queue.makeCommandBuffer())
        fence.commit()
        fence.waitUntilCompleted()
        var pixels = [Float16](repeating: 0, count: width * height * 4)
        texture.getBytes(&pixels, bytesPerRow: width * 8, from: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0)
        return pixels.map(Float.init)
    }

    private func read(_ layer: CALayer, width: Int, height: Int) throws -> [Float] {
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 32,
            bytesPerRow: width * 16, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue |
                CGBitmapInfo.floatComponents.rawValue | CGBitmapInfo.byteOrder32Little.rawValue))
        context.scaleBy(x: CGFloat(width) / layer.bounds.width, y: CGFloat(height) / layer.bounds.height)
        layer.render(in: context)
        return Array(UnsafeBufferPointer(start: context.data!.assumingMemoryBound(to: Float.self), count: width * height * 4))
    }
}
#endif
