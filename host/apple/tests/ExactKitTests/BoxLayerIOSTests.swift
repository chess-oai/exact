#if os(iOS)
import UIKit
import ImageIO
import CExact
import XCTest
@testable import ExactKit
@testable import ExactVideo
@testable import ExactEffects
@testable import ExactSvg
@testable import ExactImages

/// A box Core Animation can paint keeps no bitmap: background, one radius
/// over a mask of corners, and a uniform border are layer properties; a
/// node with no paint (a collection's spacer) has no contents at all. Only
/// what the layer cannot say still draws. UIKit, so a simulator runs it:
///   bun host/apple/build.mjs --test --ios
final class BoxLayerIOSTests: XCTestCase {
    func testAnUnevenImageBackgroundStaysBehindItsDrawnPixels() throws {
        let format = UIGraphicsImageRendererFormat(); format.scale = 1
        let png = try XCTUnwrap(UIGraphicsImageRenderer(size: CGSize(width: 80, height: 40), format: format).image { context in
            UIColor.red.setFill(); context.fill(CGRect(x: 0, y: 0, width: 40, height: 40))
        }.pngData())
        let p = Presenter(), loader = RasterLoader(), resolver = AssetResolver(root: URL(fileURLWithPath: NSTemporaryDirectory()))
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        defer { loader.shutdown(); window.isHidden = true }
        p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
        let image = NodeView(id: 1, kind: "image", presenter: p)
        p.views[1] = image; p.viewport.addSubview(image)
        image.frame = CGRect(x: 0, y: 0, width: 80, height: 40)
        image.loadGeneration = 1
        loader.load(image, source: "data:image/png;base64," + png.base64EncodedString(), resolver: resolver)
        let deadline = Date(timeIntervalSinceNow: 5)
        while image.raster == nil, Date() < deadline { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertNotNil(image.raster)
        for alpha in [255, 128] {
            image.applyStyle(["background_color": [0, 0, 255, .number(Double(alpha))],
                "border_radius_top_left": 18, "border_radius_top_right": 18,
                "border_radius_bottom_left": 18, "border_radius_bottom_right": 4])
            image.layer.displayIfNeeded()
            let context = try XCTUnwrap(CGContext(data: nil, width: 80, height: 40, bitsPerComponent: 8, bytesPerRow: 320,
                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            image.layer.render(in: context)
            let bytes = try XCTUnwrap(context.data).assumingMemoryBound(to: UInt8.self)
            func pixel(_ x: Int, _ y: Int) -> [UInt8] { Array(UnsafeBufferPointer(start: bytes + y * 320 + x * 4, count: 4)) }
            XCTAssertEqual(pixel(20, 20), [255, 0, 0, 255], "the background must not cover or tint the opaque image")
            XCTAssertEqual(pixel(60, 20), [0, 0, UInt8(alpha), UInt8(alpha)], "the transparent image leaves the background visible")
            XCTAssertEqual(pixel(0, 0), [0, 0, 0, 0], "the corner remains transparent")
        }
    }

    func testPercentageRadiusUsesBothAxesAndFollowsResize() {
        var style: NodeStyle = ["background_color": [36, 104, 172, 255]]
        for corner in ["top_left", "top_right", "bottom_right", "bottom_left"] {
            style["border_radius_" + corner] = ["pct": 50]
        }
        let n = node(style, size: CGSize(width: 160, height: 80))
        XCTAssertEqual(n.cornerSizes(in: n.bounds), Array(repeating: CGSize(width: 80, height: 40), count: 4))
        XCTAssertFalse(n.roundedPath(in: n.bounds).cgPath.contains(CGPoint(x: 20, y: 5)))
        XCTAssertTrue(n.roundedPath(in: n.bounds).cgPath.contains(CGPoint(x: 80, y: 5)))
        n.frame.size = CGSize(width: 80, height: 160)
        XCTAssertEqual(n.cornerSizes(in: n.bounds), Array(repeating: CGSize(width: 40, height: 80), count: 4))
        XCTAssertNil(FlatPaint(style), "percentage geometry cannot use a fixed-radius flat leaf")
    }

    /// The radius retains its viewport and resolves percentages per axis.
    func testACalculatedRadiusReadsTheKernelOnEachAxis() throws {
        let radius = try XCTUnwrap(CalculatedLength([
            "calc": .string("min(50%, 10vw)"),
            "env": [0, 0, 0, 0, 300, 600, 1, 1, 0, 0, 16]
        ]))
        var style: NodeStyle = ["background_color": [36, 104, 172, 255]]
        for corner in ["top_left", "top_right", "bottom_right", "bottom_left"] {
            style["border_radius_" + corner] = .calculation(radius)
        }
        let n = node(style, size: CGSize(width: 160, height: 40))
        XCTAssertEqual(n.cornerSizes(in: n.bounds), Array(repeating: CGSize(width: 30, height: 20), count: 4))
        XCTAssertNil(FlatPaint(style), "a calculated radius needs the final box")
        // Cancellation precedes the final conversion to layout precision.
        let steep = BatchValue.calculation(try XCTUnwrap(CalculatedLength([
            "calc": .string("calc(1e9 * (min(0.1%, 1px) - 0.2px) + 10px)"),
            "env": [0, 0, 0, 0, 300, 600, 1, 1, 0, 0, 16]
        ])))
        XCTAssertEqual(steep.length(basis: 200), 10)
    }

    func testPercentageRadiusClipsMaterialAndOverflowAfterResize() throws {
        var style: NodeStyle = ["overflow_x": "hidden", "overflow_y": "hidden"]
        for corner in ["top_left", "top_right", "bottom_right", "bottom_left"] {
            style["border_radius_" + corner] = ["pct": 50]
        }
        let n = node(style, size: CGSize(width: 160, height: 80))
        n.props["backgroundMaterial"] = "ultra-thin"
        n.updateMaterial()
        n.applyBoxLayer()
        let material = try XCTUnwrap(n.materialView)
        let materialMask = try XCTUnwrap(material.layer.mask as? CAShapeLayer)
        XCTAssertFalse(try XCTUnwrap(materialMask.path).contains(CGPoint(x: 20, y: 5)))
        XCTAssertTrue(try XCTUnwrap(materialMask.path).contains(CGPoint(x: 80, y: 5)))
        let clip = try XCTUnwrap(n.layer.mask as? CAShapeLayer)
        XCTAssertFalse(try XCTUnwrap(clip.path).contains(CGPoint(x: 20, y: 5)))
        n.frame.size = CGSize(width: 80, height: 160)
        n.setNeedsLayout(); n.layoutIfNeeded()
        let resized = try XCTUnwrap(material.layer.mask as? CAShapeLayer)
        XCTAssertFalse(try XCTUnwrap(resized.path).contains(CGPoint(x: 5, y: 20)))
        XCTAssertTrue(try XCTUnwrap(resized.path).contains(CGPoint(x: 5, y: 80)))
        n.applyStyle([:])
        n.updateMaterial()
        n.applyBoxLayer()
        XCTAssertNil(material.layer.mask, "a later square style removes the elliptical clip")
        XCTAssertNil(n.layer.mask)
    }

    /// Corners that differ (a chat bubble's 4 where it joins its run, 18
    /// elsewhere) clip its children through their outline: one Core
    /// Animation radius cannot say them, and the children overflowed square.
    func testOverflowWithCornersThatDifferClipsThroughTheirOutline() throws {
        var style: NodeStyle = ["overflow_x": "hidden", "overflow_y": "hidden", "background_color": [233, 233, 233, 255]]
        style["border_radius_top_left"] = 4.0
        for corner in ["top_right", "bottom_right", "bottom_left"] { style["border_radius_" + corner] = 18.0 }
        let n = node(style, size: CGSize(width: 264, height: 200))
        n.applyBoxLayer()
        n.applyBoxMask()
        let clip = try XCTUnwrap((n.clipBox?.layer.mask ?? n.layer.mask) as? CAShapeLayer, "the children are clipped by a shaped mask")
        let path = try XCTUnwrap(clip.path)
        XCTAssertFalse(path.contains(CGPoint(x: 1, y: 199)), "the 18-point bottom-left corner is cut")
        XCTAssertTrue(path.contains(CGPoint(x: 1.5, y: 1.5)), "the 4-point corner keeps nearly all")
    }

    /// One radius on some corners and none on the others (a grouped list's first row) clips the children with the
    /// clip layer's radius over its masked corners and no mask: a mask keeps the size it was built at while a resize
    /// animates the row. `applyStyle` builds the mask before the layer displays the new style, and the display pass
    /// builds it again from the corners `applyBoxLayer` gives the layer: a mask comes for corners the radius does not
    /// say and for a box too short for the radius, and goes when the radius says them.
    func testOneRadiusOnSomeCornersClipsWithTheLayersRadiusAndNoMask() {
        for shadowed in [false, true] {
            var plain: NodeStyle = ["overflow_x": "clip", "overflow_y": "clip", "background_color": white]
            // An outer shadow puts the clip on a clip box
            if shadowed { plain["box_shadow"] = [["o": [0, 2], "b": 12, "s": 0, "c": [0, 0, 0, 51]]] }
            var rounded = plain
            rounded["border_radius_top_left"] = 18; rounded["border_radius_top_right"] = 18
            var differing = rounded; differing["border_radius_top_right"] = 4
            var dashed = rounded
            dashed["border_width"] = 2; dashed["border_color_top"] = blue
            for side in ["top", "right", "bottom", "left"] { dashed["border_style_" + side] = "dashed" }
            var bevelled = rounded; bevelled["corner_shape"] = [0, 0, 0, 0]
            var continuous = rounded; continuous["corner_shape"] = ["apple", "apple", "apple", "apple"]
            let n = node(plain, size: CGSize(width: 264, height: 57))
            let clip = n.clipBox?.layer ?? n.layer
            XCTAssertEqual(n.clipBox != nil, shadowed)
            func masked() -> Bool { (n.clipBox?.layer.mask ?? n.layer.mask) is CAShapeLayer }
            for (style, mask, why) in [(rounded, false, "a radius that arrives in a later style"), (differing, true, "corners that differ"),
                                       (rounded, false, "one radius again"), (dashed, true, "a drawn box, whose layer has no radius"),
                                       (bevelled, true, "a corner shape the layer cannot draw"), (continuous, false, "Apple's curve, the layer's own"),
                                       (rounded, false, "one radius")] {
                n.applyStyle(style)
                n.layer.displayIfNeeded()
                XCTAssertEqual(masked(), mask, "\(why), shadowed: \(shadowed)")
            }
            XCTAssertTrue(clip.masksToBounds)
            XCTAssertEqual(clip.cornerRadius, 18)
            XCTAssertEqual(clip.maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner])
            n.frame.size.height = 30
            n.setNeedsLayout(); n.layoutIfNeeded()
            XCTAssertTrue(masked(), "past half the shorter side as soon as the box is laid out, shadowed: \(shadowed)")
            n.layer.displayIfNeeded()
            XCTAssertTrue(masked(), "and once the layer displays, shadowed: \(shadowed)")
        }
    }

    /// The clip layer's radius follows a resize that changes it: a transparent row that grows back past twice its
    /// radius, and a percentage radius on a box that shrinks. Its mask goes when the radius says the corners again.
    func testTheClipLayersRadiusFollowsAResize() {
        let row = node(["overflow_x": "clip", "overflow_y": "clip", "border_radius_top_left": 18, "border_radius_top_right": 18],
                       size: CGSize(width: 264, height: 57))
        var percent: NodeStyle = ["overflow_x": "clip", "overflow_y": "clip"]
        percent["border_radius_top_left"] = ["pct": 20]; percent["border_radius_top_right"] = ["pct": 20]
        let square = node(percent, size: CGSize(width: 100, height: 100))
        XCTAssertEqual(square.layer.cornerRadius, 20)
        func resize(_ n: NodeView, _ size: CGSize) {
            n.frame.size = size
            n.setNeedsLayout(); n.layoutIfNeeded(); n.layer.displayIfNeeded()
        }
        resize(row, CGSize(width: 264, height: 30))
        XCTAssertEqual(row.layer.cornerRadius, 0, "past half the shorter side")
        XCTAssertTrue(row.layer.mask is CAShapeLayer)
        resize(row, CGSize(width: 264, height: 57))
        XCTAssertEqual(row.layer.cornerRadius, 18, "within it again")
        XCTAssertNil(row.layer.mask)
        resize(square, CGSize(width: 80, height: 80))
        XCTAssertEqual(square.layer.cornerRadius, 16, "20% of the new size")
        XCTAssertNil(square.layer.mask)
    }

    /// A flight writes its own radius over all four of a flying image's corners (`FlightsIOS.swift`), whatever the
    /// style rounds: the mask stays where that radius does not say the style's corners.
    func testALayerRadiusThatDoesNotSayTheCornersKeepsTheMask() {
        var style: NodeStyle = ["overflow_x": "clip", "overflow_y": "clip", "background_color": white,
                                "border_radius_top_left": 18, "border_radius_top_right": 18]
        let n = node(style, size: CGSize(width: 264, height: 57))
        XCTAssertNil(n.layer.mask)
        let all: CACornerMask = [.layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner]
        n.layer.maskedCorners = all
        n.applyBoxMask()
        XCTAssertTrue(n.layer.mask is CAShapeLayer, "the radius rounds the corners the style leaves square")
        style["border_radius_bottom_right"] = 18; style["border_radius_bottom_left"] = 18
        style["corner_shape"] = [0, 0, 0, 0]
        n.applyStyle(style)
        n.layer.displayIfNeeded()
        n.layer.cornerRadius = 18; n.layer.maskedCorners = all
        n.applyBoxMask()
        XCTAssertTrue(n.layer.mask is CAShapeLayer, "the radius cannot draw a bevel")
    }

    func testVideoPercentageRadiusUsesTheContentEdgeAndClears() throws {
        var style: NodeStyle = ["padding_left": 10, "padding_top": 10, "padding_right": 10, "padding_bottom": 10]
        for corner in ["top_left", "top_right", "bottom_right", "bottom_left"] {
            style["border_radius_" + corner] = ["pct": 50]
        }
        let n = node(style, size: CGSize(width: 160, height: 80))
        let media = MediaPlatformView()
        n.applyContentBox(padding: [10, 10, 10, 10])
        VideoView.layout(media, in: n)
        XCTAssertEqual(media.frame, CGRect(x: 10, y: 10, width: 140, height: 60))
        let mask = try XCTUnwrap(media.layer.mask as? CAShapeLayer)
        XCTAssertFalse(try XCTUnwrap(mask.path).contains(CGPoint(x: 10, y: 5)))
        XCTAssertTrue(try XCTUnwrap(mask.path).contains(CGPoint(x: 70, y: 5)))
        n.frame.size = CGSize(width: 80, height: 160)
        n.applyContentBox(padding: [10, 10, 10, 10])
        VideoView.layout(media, in: n)
        XCTAssertEqual(media.frame, CGRect(x: 10, y: 10, width: 60, height: 140))
        let resized = try XCTUnwrap(media.layer.mask as? CAShapeLayer)
        XCTAssertFalse(try XCTUnwrap(resized.path).contains(CGPoint(x: 5, y: 10)))
        n.applyStyle([:])
        VideoView.layout(media, in: n)
        XCTAssertNil(media.layer.mask)
    }

    func testPercentageOverflowClipComposesWithAuthoredClipPath() throws {
        var style: NodeStyle = ["overflow_x": "hidden", "overflow_y": "hidden",
            "clip_path": ["commands": [["M", [0, 0]], ["L", [80, 0]], ["L", [80, 80]], ["L", [0, 80]], ["Z", []]]]]
        for corner in ["top_left", "top_right", "bottom_right", "bottom_left"] {
            style["border_radius_" + corner] = ["pct": 50]
        }
        let n = node(style, size: CGSize(width: 160, height: 80))
        n.applyBoxLayer()
        let mask = try XCTUnwrap(n.layer.mask as? CAShapeLayer)
        XCTAssertFalse(try XCTUnwrap(mask.path).contains(CGPoint(x: 20, y: 5)))
        let authored = try XCTUnwrap(mask.mask as? CAShapeLayer)
        XCTAssertTrue(try XCTUnwrap(authored.path).contains(CGPoint(x: 60, y: 40)))
        XCTAssertFalse(try XCTUnwrap(authored.path).contains(CGPoint(x: 100, y: 40)))
        let layer = n.layer
        func renderedAlpha(_ target: CALayer, _ x: Int, _ y: Int) -> UInt8 {
            let width = Int(target.bounds.width), height = Int(target.bounds.height)
            let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            target.render(in: context)
            // Raw CGContext bitmap rows run bottom-up, independently of the
            // UIKit layer's isGeometryFlipped flag. Check an unmasked reference.
            return context.data!.assumingMemoryBound(to: UInt8.self)[((height - 1 - y) * width + x) * 4 + 3]
        }
        let reference = CALayer()
        reference.frame = CGRect(x: 0, y: 0, width: 160, height: 80)
        let top = CALayer()
        top.frame = CGRect(x: 0, y: 0, width: 160, height: 20)
        top.backgroundColor = CGColor(gray: 1, alpha: 1)
        reference.addSublayer(top)
        XCTAssertEqual(renderedAlpha(reference, 40, 10), 255)
        XCTAssertEqual(renderedAlpha(reference, 40, 60), 0)
        func alpha(_ x: Int, _ y: Int) -> UInt8 {
            // An opaque descendant proves both masks clip real rendered content.
            let child = CALayer()
            child.frame = n.bounds
            child.backgroundColor = CGColor(gray: 1, alpha: 1)
            layer.addSublayer(child)
            defer { child.removeFromSuperlayer() }
            return renderedAlpha(layer, x, y)
        }
        XCTAssertEqual(alpha(20, 5), 0, "outside ellipse")
        XCTAssertEqual(alpha(60, 40), 255, "inside both masks")
        XCTAssertEqual(alpha(100, 40), 0, "outside authored clip")
        n.frame.size = CGSize(width: 80, height: 160)
        n.applyBoxLayer()
        XCTAssertEqual(alpha(5, 20), 0, "resized ellipse")
        XCTAssertEqual(alpha(40, 40), 255)
        XCTAssertEqual(alpha(40, 120), 0, "authored clip survives resize")
        n.applyStyle([:])
        n.applyBoxLayer()
        XCTAssertNil(layer.mask)
        XCTAssertEqual(alpha(5, 5), 255, "removing the style clears both masks")
    }

    func testVideoStyleChangesRefreshGeometryWithoutPropChanges() throws {
        let n = node([:], size: CGSize(width: 160, height: 80))
        let video = VideoView(owner: n)
        n.video = video
        guard let media = n.subviews.first else {
            throw missing("module", "the video module is not beside this test runner (EXACT_VIDEO_DYLIB)")
        }
        video.update()
        var style: NodeStyle = ["padding_left": 10, "padding_top": 10, "padding_right": 10, "padding_bottom": 10]
        for corner in ["top_left", "top_right", "bottom_right", "bottom_left"] {
            style["border_radius_" + corner] = ["pct": 50]
        }
        n.applyStyle(style)
        n.applyContentBox(padding: [10, 10, 10, 10])
        XCTAssertEqual(media.frame, CGRect(x: 10, y: 10, width: 140, height: 60))
        let mask = try XCTUnwrap(media.layer.mask as? CAShapeLayer)
        XCTAssertFalse(try XCTUnwrap(mask.path).contains(CGPoint(x: 10, y: 5)))
        n.applyStyle([:])
        n.applyFieldContent(["rect": NSNull()])
        XCTAssertEqual(media.frame, n.bounds)
        XCTAssertNil(media.layer.mask)
        n.applyStyle(style)
        XCTAssertNotNil(media.layer.mask)
    }

    private let white: BatchValue = [255, 255, 255, 255]
    private let blue: BatchValue = [0, 136, 255, 255]

    /// LLP 1116: a padding that resolves at layout (`min(10%, 20px)`
    /// arrives as a calculation) reads the content box the kernel published,
    /// for the box and for each side; without one, the box's bounds.
    func testAPaddingResolvedAtLayoutReadsTheKernelsContentBox() throws {
        let padding = try XCTUnwrap(CalculatedLength([
            "calc": .string("min(10%, 20px)"),
            "env": [0, 0, 0, 0, 300, 600, 1, 1, 0, 0, 16]
        ]))
        let knots: NodeStyle = ["padding_top": .calculation(padding)]
        var style = knots
        style["padding_left"] = 6; style["border_width"] = 2
        let n = node(style, size: CGSize(width: 300, height: 120))
        n.applyContentBox(padding: [20, 0, 0, 6], border: [2, 2, 2, 2])
        XCTAssertEqual(n.contentBox(), CGRect(x: 8, y: 22, width: 290, height: 96))
        XCTAssertEqual(["top", "right", "bottom", "left"].map { n.padding($0) }, [20, 0, 0, 6])
        n.applyFieldContent(["rect": NSNull()])
        XCTAssertEqual(n.contentBox(), CGRect(x: 0, y: 0, width: 300, height: 120), "a box sent none is its own content box")
    }

    /// A layout transition's size reaches a material as well as the painted
    /// surface: the material is a view the node holds, so without it a glass
    /// box jumps to its laid-out size while its border animates. It takes the
    /// laid-out bounds back when the transition ends.
    func testLayoutResizeSizesTheMaterialAndGivesItBack() throws {
        for kind in ["glass", "ultra-thin"] {
            let n = node([:], size: CGSize(width: 300, height: 48))
            n.props["backgroundMaterial"] = kind
            n.updateMaterial()
            n.applyBoxLayer()
            let material = try XCTUnwrap(n.glassSlot ?? n.materialView, kind)
            XCTAssertEqual(material.frame, n.bounds, kind)
            n.layoutResize = CGSize(width: 120, height: -8)
            n.applySurface()
            XCTAssertEqual(material.frame, CGRect(x: 0, y: 0, width: 420, height: 40), "\(kind) takes the shown size")
            n.layoutResize = CGSize(width: 60, height: 0)
            n.applySurface()
            XCTAssertEqual(material.frame, CGRect(x: 0, y: 0, width: 360, height: 48), "\(kind) follows each frame")
            n.layoutResize = .zero
            n.applySurface()
            XCTAssertNil(n.surface, kind)
            XCTAssertEqual(material.frame, n.bounds, "\(kind) gives the size back")
        }
    }

    /// A material's corners resolve at the shown size: a `50%` radius on a
    /// box that is not square is an elliptical mask, which follows the box a
    /// layout transition resizes and returns to `bounds` when it ends.
    func testLayoutResizeReshapesTheMaterialsCorners() throws {
        var style: NodeStyle = [:]
        for corner in ["top_left", "top_right", "bottom_right", "bottom_left"] { style["border_radius_" + corner] = ["pct": 50] }
        for kind in ["glass", "ultra-thin"] {
            let n = node(style, size: CGSize(width: 300, height: 48))
            n.props["backgroundMaterial"] = kind
            n.updateMaterial()
            let material = try XCTUnwrap(n.materialView, kind)
            let outline = { (material.layer.mask as? CAShapeLayer)?.path?.boundingBoxOfPath }
            XCTAssertEqual(outline(), n.bounds, kind)
            n.layoutResize = CGSize(width: 120, height: -8)
            n.applySurface()
            XCTAssertEqual(outline(), CGRect(x: 0, y: 0, width: 420, height: 40), "\(kind) is clipped to the shown box")
            n.layoutResize = .zero
            n.applySurface()
            XCTAssertEqual(outline(), n.bounds, "\(kind) is clipped to its bounds again")
        }
    }

    private func node(_ style: NodeStyle, size: CGSize = CGSize(width: 300, height: 120)) -> NodeView {
        let p = Presenter()
        let n = NodeView(id: 1, kind: "view", presenter: p)
        p.views[n.id] = n
        n.frame = CGRect(origin: .zero, size: size)
        n.applyStyle(style)
        n.layer.displayIfNeeded()
        return n
    }

    /// CSS `filter` (LLP 1055.000 D14) arriving in a later style, and
    /// leaving in one after: the box is masked while filtered and its
    /// picture is drawn with each batch; a node that never had one is
    /// neither.
    func testAFilterGainedAfterCreationIsAppliedAndOneLostIsRemoved() throws {
        let sub: [Double] = [-10, -10, 20, 20]
        // One Gaussian blur over the box's own picture (`Filter::encode`).
        let program: [Double] = sub + [1] + [0, -1, -3] + sub + [0, 2, 2]
        guard SvgFilterGPU.runs(program.map(Float.init)) else { throw missing("metal", "no GPU filter path on this host") }
        let filter: BatchValue = .object(["p": .array(program.map { .number($0) })])
        let plain: NodeStyle = ["background_color": white]
        let p = Presenter()
        let n = NodeView(id: 1, kind: "view", presenter: p)
        p.views[n.id] = n
        n.frame = CGRect(x: 0, y: 0, width: 300, height: 120)
        p.viewport.addSubview(n)
        n.applyStyle(plain)
        XCTAssertTrue(p.boxFilters!.isEmpty)
        XCTAssertNil(n.layer.mask)
        var filtered = plain; filtered["filter"] = filter
        n.applyStyle(filtered)
        XCTAssertFalse(p.boxFilters!.isEmpty, "the style that brings a filter makes the box's picture")
        XCTAssertNotNil(n.layer.mask, "the box itself is hidden behind its picture")
        n.applyStyle(plain)
        XCTAssertTrue(p.boxFilters!.isEmpty)
        XCTAssertNil(n.layer.mask)
    }

    func testAnUnpaintedNodeHasNoBitmapHoweverTall() {
        let spacer = node([:], size: CGSize(width: 402, height: 865_678))
        XCTAssertNil(spacer.layer.contents)
        XCTAssertNil(spacer.layer.backgroundColor)
    }

    func testBackgroundAndMaskedRadiusAreLayerProperties() {
        let card = node(["background_color": white, "border_radius_top_left": 24, "border_radius_top_right": 24])
        XCTAssertNil(card.layer.contents)
        XCTAssertEqual(card.layer.backgroundColor?.alpha, 1)
        XCTAssertEqual(card.layer.cornerRadius, 24)
        XCTAssertEqual(card.layer.maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner])
        XCTAssertFalse(card.layer.masksToBounds, "rounding clips nothing while the overflow is visible")
    }

    func testAUniformBorderStaysUnderTheChildrenUnlessTheyAreClipped() {
        let style: NodeStyle = ["border_width": 2, "border_color_top": blue, "border_radius_top_left": 11,
            "border_radius_top_right": 11, "border_radius_bottom_right": 11, "border_radius_bottom_left": 11]
        let open = node(style, size: CGSize(width: 22, height: 22))
        XCTAssertNil(open.layer.contents)
        XCTAssertEqual(open.layer.borderWidth, 0)
        let under = open.layer.sublayers?.first
        XCTAssertEqual(under?.borderWidth, 2)
        XCTAssertEqual(under?.cornerRadius, 11)
        var clipped = style; clipped["overflow_x"] = "hidden"; clipped["overflow_y"] = "hidden"
        let closed = node(clipped, size: CGSize(width: 22, height: 22))
        XCTAssertNil(closed.layer.contents)
        XCTAssertEqual(closed.layer.borderWidth, 2, "a clipping box's border covers what it clips")
        XCTAssertTrue(closed.layer.masksToBounds)
        XCTAssertNil(closed.boxBorder)
    }

    /// A row's separator (`border-bottom`) is a rectangle on a shape layer
    /// under the children: no backing store of the row's size for a hairline.
    func testSidesInOneColourAreAShapeLayer() throws {
        let row = node(["background_color": white, "border_width_bottom": 0.5, "border_width_left": 2, "border_color_top": blue])
        XCTAssertNil(row.layer.contents, "sides in one colour keep no bitmap")
        XCTAssertEqual(row.layer.backgroundColor?.alpha, 1)
        let edges = try XCTUnwrap(row.boxBorder as? CAShapeLayer)
        XCTAssertTrue(row.layer.sublayers?.first === edges, "under the children")
        XCTAssertEqual(edges.fillColor?.components, row.color("border_color_top", .clear).cgColor.components)
        let path = try XCTUnwrap(edges.path)
        XCTAssertTrue(path.contains(CGPoint(x: 150, y: 119.75)), "the bottom side")
        XCTAssertTrue(path.contains(CGPoint(x: 1, y: 60)), "the left side")
        XCTAssertFalse(path.contains(CGPoint(x: 150, y: 60)), "nothing inside")
        XCTAssertFalse(path.contains(CGPoint(x: 299, y: 60)), "no right side")
    }

    func testWhatTheLayerCannotSayStillDraws() {
        let sides = node(["background_color": white, "border_width_bottom": 1, "border_width_top": 1,
            "border_color_top": blue, "border_color_bottom": white])
        XCTAssertNotNil(sides.layer.contents, "sides in two colours draw")
        XCTAssertNil(sides.layer.backgroundColor, "and so does its background, once")
        let corners = node(["background_color": white, "border_radius_top_left": 8, "border_radius_bottom_right": 20])
        XCTAssertNil(corners.layer.contents, "unequal radii use a shape mask")
        XCTAssertEqual(corners.layer.cornerRadius, 0)
    }

    /// A photo the pixel grid draws a device pixel wider than layout's box
    /// fills the drawn box: clipped at layout's width, its last column was
    /// bare, a hairline between two photos that meet.
    func testAnImageFillsItsBoxAsTheGridDrawsIt() throws {
        let png = try XCTUnwrap(UIGraphicsImageRenderer(size: CGSize(width: 60, height: 40)).image { context in
            UIColor.red.setFill(); context.fill(CGRect(x: 0, y: 0, width: 60, height: 40))
        }.pngData())
        let p = Presenter(), loader = RasterLoader(), resolver = AssetResolver(root: URL(fileURLWithPath: NSTemporaryDirectory()))
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        defer { loader.shutdown(); window.isHidden = true }
        p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
        p.viewport.traitOverrides.displayScale = 3
        p.viewport.updateTraitsIfNeeded(); p.root.updateTraitsIfNeeded()
        let image = NodeView(id: 1, kind: "image", presenter: p)
        p.views[1] = image; p.viewport.addSubview(image)
        image.applyStyle(["object_fit": .string("cover")])
        // 6 to 81.5 points is 18 to 244.5 device pixels, drawn as 18 to 245
        p.applyFrame(image, CGRect(x: 6, y: 6, width: 75.5, height: 75.5))
        XCTAssertEqual(image.bounds.width, 227.0 / 3, accuracy: 1e-9)
        image.loadGeneration = 1
        loader.load(image, source: "data:image/png;base64," + png.base64EncodedString(), resolver: resolver)
        let deadline = Date(timeIntervalSinceNow: 5)
        while image.raster == nil, Date() < deadline { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
        image.layer.displayIfNeeded()
        let clip = try XCTUnwrap(image.imageLayer)
        XCTAssertEqual(clip.frame, image.bounds, "the picture's clip is the drawn box, not layout's 75.5 points")
        // The drawn box's last device-pixel column, 226, past layout's 75.5 points (226.5), is painted
        let ctx = try XCTUnwrap(CGContext(data: nil, width: 227, height: 3, bitsPerComponent: 8, bytesPerRow: 227 * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.scaleBy(x: 3, y: 3)
        image.layer.render(in: ctx)
        let bytes = try XCTUnwrap(ctx.data).assumingMemoryBound(to: UInt8.self)
        XCTAssertEqual([bytes[226 * 4], bytes[226 * 4 + 3]], [255, 255], "its last column is the picture's")
    }

    /// An image's decoded pixels are its clip's own contents where the clip's
    /// gravity says the fit (LLP 1171 D25), carrying the radius, with no
    /// bitmap painted for the view. Placed off centre (`object-position`), or
    /// decoded at another aspect than the natural one that `contain` and
    /// `cover` fit by, they are a fitted sublayer's, which keeps the natural
    /// aspect; under a radius the clip cannot say (padding over a radius),
    /// they draw.
    func testAnImagesPixelsAreItsClipsContents() throws {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("exact-image-layer-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        for (name, width, height) in [("wide.png", 200, 100), ("skewed.png", 4000, 1001)] {
            let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            context.setFillColor(red: 1, green: 0, blue: 0, alpha: 1); context.fill(CGRect(x: 0, y: 0, width: width, height: height))
            let destination = try XCTUnwrap(CGImageDestinationCreateWithURL(root.appendingPathComponent(name) as CFURL, "public.png" as CFString, 1, nil))
            CGImageDestinationAddImage(destination, try XCTUnwrap(context.makeImage()), nil)
            XCTAssertTrue(CGImageDestinationFinalize(destination))
        }

        let p = Presenter(), loader = RasterLoader(), resolver = AssetResolver(root: root)
        defer { loader.shutdown(); withExtendedLifetime(resolver) {} }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 300))
        p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
        func image(_ id: UInt32, _ style: NodeStyle, _ source: String = "wide.png") -> NodeView {
            let n = NodeView(id: id, kind: "image", presenter: p)
            p.views[id] = n; p.viewport.addSubview(n)
            n.frame = CGRect(x: 0, y: 0, width: 40, height: 40)
            n.applyStyle(style)
            n.loadGeneration = 1
            loader.load(n, source: source, resolver: resolver)
            return n
        }
        let avatar = image(1, ["object_fit": .string("cover"), "border_radius_top_left": 20, "border_radius_top_right": 20,
            "border_radius_bottom_right": 20, "border_radius_bottom_left": 20])
        let padded = image(2, ["object_fit": .string("cover"), "padding_left": 4, "border_radius_top_left": 20,
            "border_radius_top_right": 20, "border_radius_bottom_right": 20, "border_radius_bottom_left": 20])
        padded.applyContentBox(padding: [0, 0, 0, 4])
        let centred: BatchValue = .array([.object(["pct": .number(50)]), .object(["pct": .number(50)])])
        let topLeft: BatchValue = .array([.object(["pct": .number(0)]), .object(["pct": .number(0)])])
        let skewed = image(3, ["object_fit": .string("cover"), "object_position": topLeft], "skewed.png")
        let skewedCentred = image(5, ["object_fit": .string("cover"), "object_position": centred], "skewed.png")
        let explicit = image(6, ["object_fit": .string("cover"), "object_position": centred])
        let letterboxed = image(4, ["object_fit": .string("contain"), "border_radius_top_left": 8, "border_radius_top_right": 8,
            "border_radius_bottom_right": 8, "border_radius_bottom_left": 8])
        let end = Date(timeIntervalSinceNow: 5)
        while (avatar.raster == nil || padded.raster == nil || skewed.raster == nil || letterboxed.raster == nil || skewedCentred.raster == nil || explicit.raster == nil) && Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)) }
        for n in [avatar, padded, skewed, letterboxed, skewedCentred, explicit] { n.layer.displayIfNeeded() }

        let sub = try XCTUnwrap(avatar.imageLayer)
        XCTAssertTrue((sub.contents as AnyObject?) === avatar.raster?.image.image)
        XCTAssertNil(sub.sublayers, "no fitted sublayer")
        XCTAssertNil(avatar.layer.contents, "no bitmap of the view's size")
        XCTAssertEqual(sub.frame, avatar.bounds)
        XCTAssertEqual(sub.contentsGravity, .resizeAspectFill)
        XCTAssertEqual(sub.cornerRadius, 20); XCTAssertTrue(sub.masksToBounds)

        XCTAssertNil(padded.imageLayer)
        XCTAssertNotNil(padded.layer.contents, "a radius over a padded content box draws")

        // A rounded `contain` image that leaves part of its box empty is
        // clipped by the box's corners, not drawn.
        let boxed = try XCTUnwrap(letterboxed.imageLayer)
        XCTAssertNil(letterboxed.layer.contents)
        XCTAssertEqual(boxed.frame, letterboxed.bounds)
        XCTAssertTrue((boxed.contents as AnyObject?) === letterboxed.raster?.image.image)
        XCTAssertEqual(boxed.contentsGravity, .resizeAspect)
        XCTAssertEqual(boxed.cornerRadius, 8); XCTAssertTrue(boxed.masksToBounds)

        XCTAssertNil(explicit.imageLayer?.sublayers, "an explicit 50% 50% centres it")
        XCTAssertTrue((explicit.imageLayer?.contents as AnyObject?) === explicit.raster?.image.image)

        // Decoded at the box's size, the aspect differs from the natural one,
        // which `cover` fits by: centred or not, the fitted rectangle keeps it.
        let reduced = try XCTUnwrap(skewed.raster?.image.image)
        XCTAssertLessThan(reduced.width, 4000, "decoded at the box's size")
        XCTAssertNotEqual(Double(reduced.width) / Double(reduced.height), 4000.0 / 1001, accuracy: 0.001)
        XCTAssertNil(skewedCentred.imageLayer?.contents)
        XCTAssertEqual(try XCTUnwrap(skewedCentred.imageLayer?.sublayers?.first).bounds.width, 40 * 4000.0 / 1001, accuracy: 0.0001)
        let skewedSub = try XCTUnwrap(skewed.imageLayer)
        let skewedWhole = try XCTUnwrap(skewedSub.sublayers?.first)
        XCTAssertEqual(skewedWhole.contentsGravity, .resize)
        let fitted = 40 * 4000.0 / 1001
        XCTAssertEqual(skewedWhole.bounds.width, fitted, accuracy: 0.0001)
        XCTAssertEqual(skewedWhole.frame.minX, 0, accuracy: 0.0001, "at the box's left edge")

        window.layoutIfNeeded(); CATransaction.flush()
        // UIKit's animated bounds and the pixels must cover the same box throughout a resize.
        UIView.animate(withDuration: 0.8) {
            avatar.frame.size = CGSize(width: 160, height: 80)
            avatar.applyImageLayer()
        }
        let viewBounds = try XCTUnwrap((avatar.layer.animation(forKey: "bounds") ?? avatar.layer.animation(forKey: "bounds.size")) as? CABasicAnimation)
        let pixelsBounds = try XCTUnwrap((sub.animation(forKey: "bounds") ?? sub.animation(forKey: "bounds.size")) as? CABasicAnimation)
        XCTAssertEqual(pixelsBounds.duration, viewBounds.duration, accuracy: 0.001)
        XCTAssertEqual(pixelsBounds.keyPath, viewBounds.keyPath)
        XCTAssertEqual(pixelsBounds.fromValue as? NSValue, viewBounds.fromValue as? NSValue)
        XCTAssertEqual(sub.bounds.size, avatar.bounds.size)
        XCTAssertEqual(sub.animation(forKey: "position")?.duration ?? 0, viewBounds.duration, accuracy: 0.001, "its centre moves with the box")
        XCTAssertEqual(sub.contentsGravity, .resizeAspectFill, "which crops the pixels in each frame")
        XCTAssertFalse(sub.animationKeys()?.contains { $0.hasPrefix("contents") } ?? false)
        UIView.animate(withDuration: 0.8) {
            skewed.frame.size = CGSize(width: 160, height: 80)
            skewed.applyImageLayer()
        }
        func halfwayBounds(_ layer: CALayer) throws -> CGSize {
            let animation = try XCTUnwrap((layer.animation(forKey: "bounds") ?? layer.animation(forKey: "bounds.size")) as? CABasicAnimation)
            let from = try XCTUnwrap(animation.fromValue as? NSValue)
            let size = animation.keyPath == "bounds.size" ? from.cgSizeValue : from.cgRectValue.size
            return CGSize(width: (size.width + layer.bounds.width) / 2, height: (size.height + layer.bounds.height) / 2)
        }
        let fittedHalfway: CGSize
        if let whole = skewedSub.sublayers?.first, whole.contents != nil {
            fittedHalfway = try halfwayBounds(whole)
        } else {
            let visible = try halfwayBounds(skewedSub), crop = skewedSub.contentsRect
            fittedHalfway = CGSize(width: visible.width / crop.width, height: visible.height / crop.height)
        }
        XCTAssertEqual(fittedHalfway.width / fittedHalfway.height, 4000.0 / 1001, accuracy: 0.0001,
                       "a decoded cover keeps its natural aspect halfway through UIKit's resize")
        avatar.layer.removeAllAnimations(); sub.removeAllAnimations()
        UIView.performWithoutAnimation {
            avatar.frame.size = CGSize(width: 80, height: 80)
            avatar.applyImageLayer()
        }
        XCTAssertNil(sub.animationKeys(), "an ordinary layout must not introduce an implicit animation")

        avatar.raster = nil
        XCTAssertNil(avatar.imageLayer, "no pixels outlive the lease")
        XCTAssertNil(sub.superlayer)
        padded.raster = nil; skewed.raster = nil; letterboxed.raster = nil; skewedCentred.raster = nil; explicit.raster = nil
    }

    /// An image's pixels move between its clip and a fitted picture in the caller's animation: taken from the clip,
    /// the fitted picture starts where the clip showed it, centred or letterboxed, and moves to its place; moving back
    /// to the centre, it finishes the move, through further passes and showing their sampling, before the clip takes
    /// the pixels.
    func testAnImageMovesBetweenItsClipAndAFittedPictureInUIKitsAnimation() throws {
        let png = try XCTUnwrap(UIGraphicsImageRenderer(size: CGSize(width: 80, height: 40)).image { context in
            UIColor.red.setFill(); context.fill(CGRect(x: 0, y: 0, width: 40, height: 40))
            UIColor.blue.setFill(); context.fill(CGRect(x: 40, y: 0, width: 40, height: 40))
        }.pngData())
        let p = Presenter(), loader = RasterLoader(), resolver = AssetResolver(root: URL(fileURLWithPath: NSTemporaryDirectory()))
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        defer { loader.shutdown(); window.isHidden = true }
        p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
        let centred: BatchValue = .array([.object(["pct": .number(50)]), .object(["pct": .number(50)])])
        let left: BatchValue = .array([.object(["pct": .number(0)]), .object(["pct": .number(50)])])
        let image = NodeView(id: 1, kind: "image", presenter: p)
        p.views[1] = image; p.viewport.addSubview(image)
        image.frame = CGRect(x: 0, y: 0, width: 40, height: 40)
        image.applyStyle(["object_fit": .string("cover"), "object_position": centred])
        image.loadGeneration = 1
        loader.load(image, source: "data:image/png;base64," + png.base64EncodedString(), resolver: resolver)
        let end = Date(timeIntervalSinceNow: 5)
        while image.raster == nil && Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
        image.layer.displayIfNeeded(); window.layoutIfNeeded(); CATransaction.flush()
        let clip = try XCTUnwrap(image.imageLayer)
        XCTAssertNotNil(clip.contents, "centred, the clip holds the pixels")
        func start(_ layer: CALayer) throws -> CGPoint {
            let key = try XCTUnwrap(layer.animationKeys()?.first { $0.hasPrefix("position") })
            let move = try XCTUnwrap(layer.animation(forKey: key) as? CABasicAnimation)
            let from = try XCTUnwrap(move.fromValue as? NSValue).cgPointValue
            return move.isAdditive ? CGPoint(x: layer.position.x + from.x, y: layer.position.y + from.y) : from
        }

        UIView.animate(withDuration: 0.3) {
            image.applyStyle(["object_fit": .string("cover"), "object_position": left])
            image.applyImageLayer()
        }
        let picture = try XCTUnwrap(clip.sublayers?.first)
        XCTAssertNil(clip.contents)
        XCTAssertEqual(picture.frame, CGRect(x: 0, y: 0, width: 80, height: 40), "its left half in the box")
        XCTAssertEqual(try start(picture), CGPoint(x: 20, y: 20), "from the centre, where the clip showed it")

        picture.removeAllAnimations()
        UIView.animate(withDuration: 0.3) {
            image.applyStyle(["object_fit": .string("cover"), "object_position": centred])
            image.applyImageLayer()
        }
        XCTAssertTrue(clip.sublayers?.first === picture, "the fitted picture finishes its move")
        XCTAssertNil(clip.contents)
        XCTAssertEqual(try start(picture), CGPoint(x: 40, y: 20))
        XCTAssertEqual(picture.frame, CGRect(x: -20, y: 0, width: 80, height: 40))
        // Applied again while it moves, with another sampling, it keeps moving and shows that sampling
        image.applyStyle(["object_fit": .string("cover"), "object_position": centred, "image_rendering": .string("crisp-edges")])
        image.applyImageLayer(); image.layer.displayIfNeeded()
        XCTAssertTrue(clip.sublayers?.first === picture, "still moving")
        XCTAssertNil(clip.contents)
        XCTAssertEqual(picture.magnificationFilter, .nearest)
        let landed = Date(timeIntervalSinceNow: 5)
        while clip.contents == nil && Date() < landed { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertNotNil(clip.contents, "the clip takes the pixels once the move lands")
        XCTAssertNil(clip.sublayers)
        XCTAssertEqual(clip.magnificationFilter, .nearest)

        // Taken from a clip that letterboxed them (`contain`), the fitted picture starts at the letterbox
        image.applyStyle(["object_fit": .string("contain"), "object_position": centred])
        image.applyImageLayer(); CATransaction.flush()
        XCTAssertEqual(clip.contentsGravity, .resizeAspect)
        UIView.animate(withDuration: 0.3) {
            image.applyStyle(["object_fit": .string("cover"), "object_position": left])
            image.applyImageLayer()
        }
        let boxed = try XCTUnwrap(clip.sublayers?.first)
        let grow = try XCTUnwrap((boxed.animation(forKey: "bounds") ?? boxed.animation(forKey: "bounds.size")) as? CABasicAnimation)
        let delta = try XCTUnwrap(grow.fromValue as? NSValue)
        let size = grow.keyPath == "bounds.size" ? delta.cgSizeValue : delta.cgRectValue.size
        let from = grow.isAdditive ? CGSize(width: boxed.bounds.width + size.width, height: boxed.bounds.height + size.height) : size
        XCTAssertEqual(from, CGSize(width: 40, height: 20), "the letterboxed picture, not the cover's")
        XCTAssertEqual(boxed.bounds.size, CGSize(width: 80, height: 40))
        clip.removeAllAnimations(); boxed.removeAllAnimations(); CATransaction.flush()

        // Centred while only the clip moves (a box widening to the left-placed cover), the fitted picture stays until
        // the clip lands
        UIView.animate(withDuration: 0.3) { image.frame.size = CGSize(width: 80, height: 40); image.applyImageLayer() }
        XCTAssertNotNil(clip.animation(forKey: "bounds") ?? clip.animation(forKey: "bounds.size"))
        XCTAssertNil(boxed.animationKeys())
        image.applyStyle(["object_fit": .string("cover"), "object_position": centred]); image.applyImageLayer()
        XCTAssertTrue(clip.sublayers?.first === boxed, "kept while the clip moves")
        let clipLanded = Date(timeIntervalSinceNow: 5)
        while clip.contents == nil && Date() < clipLanded { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertNotNil(clip.contents, "the clip takes the pixels once it lands")
        XCTAssertNil(clip.sublayers)

        // Centred while a move that began placed at the left goes on, the fitted picture stays until it lands
        image.applyStyle(["object_fit": .string("cover"), "object_position": left])
        UIView.performWithoutAnimation { image.frame.size = CGSize(width: 40, height: 30); image.applyImageLayer() }
        CATransaction.flush()
        let shrunk = try XCTUnwrap(clip.sublayers?.first)
        XCTAssertEqual(shrunk.frame, CGRect(x: 0, y: 0, width: 60, height: 30))
        UIView.animate(withDuration: 0.3) { image.frame.size = CGSize(width: 80, height: 40); image.applyImageLayer() }
        XCTAssertNotNil(shrunk.animation(forKey: "bounds") ?? shrunk.animation(forKey: "bounds.size"))
        image.applyStyle(["object_fit": .string("cover"), "object_position": centred]); image.applyImageLayer()
        XCTAssertTrue(clip.sublayers?.first === shrunk, "kept while it moves")
        let moveLanded = Date(timeIntervalSinceNow: 5)
        while clip.contents == nil && Date() < moveLanded { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertNotNil(clip.contents, "the clip takes the pixels once the move lands")
        XCTAssertNil(clip.sublayers)
        image.raster = nil
    }

    /// An image's half-transparent pixels show once: in the GPU capture (`Shadow`) while they change hands in the
    /// transaction it captures in, between the clip's own contents and a fitted sublayer, the clip animating, since it
    /// mirrors the model's contents and sublayers and only what an animation drives as presented; and in a box whose
    /// sides `draw(_:)` paints, which paints no pixels a layer shows.
    func testAnImagesPixelsShowOnce() throws {
        let png = try XCTUnwrap(UIGraphicsImageRenderer(size: CGSize(width: 40, height: 40)).image { context in
            UIColor(red: 1, green: 0, blue: 0, alpha: 0.5).setFill(); context.fill(CGRect(x: 0, y: 0, width: 40, height: 40))
        }.pngData())
        let p = Presenter(), loader = RasterLoader(), resolver = AssetResolver(root: URL(fileURLWithPath: NSTemporaryDirectory()))
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        defer { loader.shutdown(); window.isHidden = true }
        p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
        func image(_ id: UInt32, _ style: NodeStyle) -> NodeView {
            let n = NodeView(id: id, kind: "image", presenter: p)
            p.views[id] = n; p.viewport.addSubview(n)
            n.frame = CGRect(x: 0, y: 0, width: 40, height: 40)
            n.applyStyle(style)
            n.loadGeneration = 1
            loader.load(n, source: "data:image/png;base64," + png.base64EncodedString(), resolver: resolver)
            return n
        }
        let centred: BatchValue = .array([.object(["pct": .number(50)]), .object(["pct": .number(50)])])
        let topLeft: BatchValue = .array([.object(["pct": .number(0)]), .object(["pct": .number(0)])])
        let held = image(1, ["object_position": centred])
        let blue: BatchValue = .array([0, 0, 255, 255].map { .number($0) }), red: BatchValue = .array([255, 0, 0, 255].map { .number($0) })
        let sided = image(2, ["border_width": 2, "border_color_top": red, "border_color_right": blue, "border_color_bottom": blue, "border_color_left": blue])
        let end = Date(timeIntervalSinceNow: 5)
        while (held.raster == nil || sided.raster == nil) && Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
        held.layer.displayIfNeeded(); sided.layer.displayIfNeeded()

        func alpha(_ bitmap: Bitmap) throws -> Int { Int(try XCTUnwrap(bitmap.bytes).assumingMemoryBound(to: UInt8.self)[(20 * 40 + 20) * 4 + 3]) }
        XCTAssertTrue(sided.boxDrawn)
        XCTAssertNotNil(sided.imageLayer)
        let drawn = try XCTUnwrap(Bitmap.blank(width: 40, height: 40))
        sided.layer.render(in: drawn.context)
        XCTAssertEqual(try alpha(drawn), 128, accuracy: 2, "the clip's pixels, not drawn under them again")

        guard let shadow = Shadow.shared else { throw XCTSkip("the GPU capture needs a Metal device") }
        let clip = try XCTUnwrap(held.imageLayer)
        XCTAssertNotNil(clip.contents)
        // An animation that holds the opacity at 1 keeps the clip animating
        let pulse = CABasicAnimation(keyPath: "opacity"); pulse.fromValue = 1; pulse.toValue = 1; pulse.duration = 60
        clip.add(pulse, forKey: "pulse")
        CATransaction.flush()
        func captured() throws -> Int {
            let bitmap = try XCTUnwrap(Bitmap.blank(width: 40, height: 40))
            XCTAssertTrue(shadow.render(held, scale: 1, into: bitmap))
            return try alpha(bitmap)
        }
        XCTAssertEqual(try captured(), 128, accuracy: 2)
        held.applyStyle(["object_position": topLeft]); held.applyImageLayer()
        XCTAssertNil(clip.contents); XCTAssertNotNil(clip.sublayers?.first)
        XCTAssertEqual(try captured(), 128, accuracy: 2, "handed to a fitted sublayer in this transaction, once")
        CATransaction.flush()
        held.applyStyle(["object_position": centred]); held.applyImageLayer()
        XCTAssertNotNil(clip.contents); XCTAssertNil(clip.sublayers)
        XCTAssertEqual(try captured(), 128, accuracy: 2, "taken back by the clip in this transaction, once")
        held.raster = nil; sided.raster = nil
    }

    /// A `-exact-tint-color` draws the bitmap as a template from the same decoded
    /// pixels, through `draw(_:)` (a canvas capture drops a mask layer): the
    /// opaque half takes the tint, the transparent half stays clear, and a
    /// `light-dark()` tint follows a live appearance change. Without the row
    /// the pixels are a layer's contents again.
    /// A bordered rounded image's pixels end at the border's inner curve
    /// (CSS Backgrounds 3 §5.3), as `BoxLayerMacTests` checks on AppKit.
    func testABorderedRoundedImageIsClippedToTheBordersInnerCurve() throws {
        let format = UIGraphicsImageRendererFormat(); format.scale = 1
        let png = try XCTUnwrap(UIGraphicsImageRenderer(size: CGSize(width: 100, height: 100), format: format).image { context in
            UIColor.red.setFill(); context.fill(CGRect(x: 0, y: 0, width: 100, height: 100))
        }.pngData())
        let p = Presenter(), loader = RasterLoader(), resolver = AssetResolver(root: URL(fileURLWithPath: NSTemporaryDirectory()))
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        defer { loader.shutdown(); window.isHidden = true }
        p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
        let image = NodeView(id: 1, kind: "image", presenter: p)
        defer { image.raster = nil }
        p.views[1] = image; p.viewport.addSubview(image)
        image.frame = CGRect(x: 0, y: 0, width: 100, height: 100)
        image.applyStyle(["border_width": 10, "border_radius_top_left": 30, "border_radius_top_right": 30,
            "border_radius_bottom_left": 30, "border_radius_bottom_right": 30])
        image.loadGeneration = 1
        loader.load(image, source: "data:image/png;base64," + png.base64EncodedString(), resolver: resolver)
        let deadline = Date(timeIntervalSinceNow: 5)
        while image.raster == nil, Date() < deadline { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertNotNil(image.raster)
        image.applyFieldContent(["rect": [10.0, 10.0, 80.0, 80.0]])
        image.layer.displayIfNeeded()
        let context = try XCTUnwrap(CGContext(data: nil, width: 100, height: 100, bitsPerComponent: 8, bytesPerRow: 400,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        image.layer.render(in: context)
        let bytes = try XCTUnwrap(context.data).assumingMemoryBound(to: UInt8.self)
        func alpha(_ x: Int, _ y: Int) -> UInt8 { bytes[y * 400 + x * 4 + 3] }
        for (x, y) in [(12, 12), (88, 12), (12, 88), (88, 88)] {
            XCTAssertEqual(alpha(x, y), 0, "(\(x), \(y)) is inside the border box's curve but outside the content edge's")
        }
        for (x, y) in [(20, 20), (80, 80), (50, 11)] {
            XCTAssertEqual(alpha(x, y), 255, "(\(x), \(y)) is inside the content edge's curve")
        }
    }

    func testATintedImageIsItsAlphaInTheTint() throws {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("exact-image-tint-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        let context = try XCTUnwrap(CGContext(data: nil, width: 200, height: 100, bitsPerComponent: 8, bytesPerRow: 800,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(red: 0, green: 0, blue: 0, alpha: 1); context.fill(CGRect(x: 0, y: 0, width: 100, height: 100))
        let destination = try XCTUnwrap(CGImageDestinationCreateWithURL(root.appendingPathComponent("mark.png") as CFURL, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(destination, try XCTUnwrap(context.makeImage()), nil)
        XCTAssertTrue(CGImageDestinationFinalize(destination))

        let p = Presenter(), loader = RasterLoader(), resolver = AssetResolver(root: root)
        defer { loader.shutdown(); withExtendedLifetime(resolver) {} }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 300))
        p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
        let tint: BatchValue = [[0, 0, 0, 255], [255, 255, 255, 255]]
        let mark = NodeView(id: 1, kind: "image", presenter: p)
        p.views[1] = mark; p.viewport.addSubview(mark)
        mark.frame = CGRect(x: 0, y: 0, width: 80, height: 40)
        mark.applyStyle(["object_fit": .string("contain"), "tint_color": tint])
        mark.loadGeneration = 1
        loader.load(mark, source: "mark.png", resolver: resolver)
        let end = Date(timeIntervalSinceNow: 5)
        while mark.raster == nil && Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)) }
        window.overrideUserInterfaceStyle = .light
        window.layoutIfNeeded(); mark.layer.displayIfNeeded()

        // The view's paint inside the opaque left half and the transparent right half.
        func samples() throws -> [UInt8] {
            let ctx = try XCTUnwrap(CGContext(data: nil, width: 80, height: 40, bitsPerComponent: 8, bytesPerRow: 320,
                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            mark.layer.render(in: ctx)
            let bytes = try XCTUnwrap(ctx.data).assumingMemoryBound(to: UInt8.self)
            return [20, 60].flatMap { x in (0..<4).map { bytes[20 * 320 + x * 4 + $0] } }
        }
        XCTAssertNil(mark.imageLayer, "the template is drawn")
        XCTAssertTrue(mark.drawsPaint)
        XCTAssertEqual(try samples(), [0, 0, 0, 255, 0, 0, 0, 0])

        window.overrideUserInterfaceStyle = .dark
        window.layoutIfNeeded(); mark.layer.displayIfNeeded()
        XCTAssertEqual(try samples(), [255, 255, 255, 255, 0, 0, 0, 0], "light-dark() follows the appearance")

        mark.applyStyle(["object_fit": .string("contain")])
        mark.layer.displayIfNeeded()
        XCTAssertTrue((mark.imageContentLayer?.contents as AnyObject?) === mark.raster?.image.image)
        mark.raster = nil
    }

    /// A scroller's children are its scroll view's, so its radius reaches them as the scroll view's corner
    /// (expo/exact#1442): one radius over the corners that have one, on Apple's continuous curve where the style
    /// asks, following the style, the box's size and a reach past the box. Under a border the scroll view sits at the
    /// padding box (expo/exact#1947) and clips with its bounds and the padding edge's radius, again after a layout
    /// transition; an edge its layer can't say is a mask that stays over the box as the scroll view scrolls.
    /// A zoomed scroller keeps its zoom. Corners that differ leave the scroll view square, and so does a box whose
    /// own layer clips.
    func testAScrollersRadiusClipsItsContent() throws {
        let p = Presenter(), window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        defer { window.isHidden = true }
        p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
        let all: CACornerMask = [.layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner]
        let red: [UInt8] = [255, 0, 0, 255], blue: [UInt8] = [0, 0, 255, 255], clear: [UInt8] = [0, 0, 0, 0]
        func look(_ rows: [String: Any], x: String = "auto") -> [String: Any] {
            ["op": "style", "id": 2, "style": rows.merging(["overflow_x": x, "overflow_y": "auto", "min_zoom": 1, "max_zoom": 4,
                                                             "background_color": [0, 0, 255, 255]]) { a, _ in a }]
        }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"], ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "style": ["background_color": [255, 0, 0, 255]]],
            look(["border_radius": 24.0]),
            ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 200], ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 120, "h": 120],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 120, "h": 300], ["op": "content", "id": 2, "w": 120, "h": 300],
            ["op": "props", "id": 2, "set": ["scrollZoom": "2"]],
        ]))
        let node = try XCTUnwrap(p.views[2]), child = try XCTUnwrap(p.views[3]), scroll = try XCTUnwrap(node.scroll)
        /// The scroller as its layers draw it, 120 points square at 1x: the pixel at a point. The child covers the
        /// whole box, over its blue ground.
        func shot() throws -> (Int, Int) -> [UInt8] {
            window.layoutIfNeeded()
            node.layer.displayIfNeeded(); child.layer.displayIfNeeded()
            let context = try XCTUnwrap(CGContext(data: nil, width: 120, height: 120, bitsPerComponent: 8, bytesPerRow: 480,
                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            // A bitmap's rows run top down and its context's y bottom up: the layer is drawn top down into it.
            context.translateBy(x: 0, y: 120); context.scaleBy(x: 1, y: -1)
            node.layer.render(in: context)
            let bytes = Array(UnsafeBufferPointer(start: try XCTUnwrap(context.data).assumingMemoryBound(to: UInt8.self), count: 120 * 480))
            return { x, y in Array(bytes[(y * 480 + x * 4)..<(y * 480 + x * 4 + 4)]) }
        }
        var at = try shot()
        XCTAssertFalse(node.clipsToBounds, "a box that scrolls both axes leaves the clip to its scroll view")
        XCTAssertEqual(scroll.layer.cornerRadius, 24)
        XCTAssertEqual(scroll.layer.maskedCorners, all)
        XCTAssertEqual(scroll.layer.cornerCurve, .circular)
        XCTAssertTrue(scroll.clipsToBounds)
        XCTAssertNil(scroll.layer.mask, "with no border the layer's radius is the padding edge")
        XCTAssertEqual(at(60, 60), red, "the child fills the scroller")
        XCTAssertEqual(at(3, 3), clear, "and stops at the curve")
        XCTAssertEqual(scroll.zoomScale, 2)

        // An 8 point border: the padding edge's corner has radius 16 round the box's centre, (24, 24). (10, 10) is
        // 19.8 from it, inside the box's curve and outside the padding edge's; (14, 14) is 14.1 from it, inside both.
        p.apply(wireBatch([look(["border_radius": 24.0, "border_width": 8.0, "border_color_top": [0, 255, 0, 128]])]))
        /// Half green over the blue ground, with none of the child's red.
        func borderOverGround(_ ink: [UInt8], _ message: String) {
            XCTAssertEqual(ink[0], 0, message)
            XCTAssertEqual(Double(ink[1]), 128, accuracy: 2, message)
            XCTAssertEqual(Double(ink[2]), 127, accuracy: 2, message)
        }
        for offset: CGFloat in [0, 40] {
            scroll.contentOffset.y = offset
            at = try shot()
            XCTAssertEqual(scroll.contentOffset.y, offset)
            XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 104, height: 104), "the scroll view is at the padding box")
            XCTAssertNil(scroll.layer.mask, "no mask moves with it, scrolled by \(offset)")
            XCTAssertEqual(scroll.layer.cornerRadius, 16, "the padding edge's radius")
            XCTAssertEqual(at(60, 60), red)
            XCTAssertEqual(at(14, 14), red, "the child reaches the padding edge's curve, scrolled by \(offset)")
            borderOverGround(at(10, 10), "and stops there, so a translucent border shows the ground in its corner, scrolled by \(offset)")
            borderOverGround(at(60, 4), "and along its side, scrolled by \(offset)")
            XCTAssertEqual(at(3, 3), clear)
        }
        scroll.contentOffset.y = 0
        node.layoutResize = CGSize(width: 0, height: 20); node.applyTransform(); node.applySurface()
        XCTAssertNotNil(scroll.layer.mask, "a layout transition's surface masks the scroll view at its own size")
        for offset: CGFloat in [0, 40] {
            scroll.contentOffset.y = offset
            scroll.layoutIfNeeded()
            XCTAssertTrue(node.hitTest(CGPoint(x: 60, y: 116), with: nil) === child, "expanded surface admits hits past original padding edge, offset \(offset)")
        }
        node.layoutResize = CGSize(width: 0, height: -40); node.applyTransform(); node.applySurface()
        for offset: CGFloat in [0, 40] {
            scroll.contentOffset.y = offset
            scroll.layoutIfNeeded()
            XCTAssertTrue(node.hitTest(CGPoint(x: 60, y: 76), with: nil) === scroll, "contracted surface rejects hits outside shrunk padding edge, offset \(offset)")
            XCTAssertNil(node.hitTest(CGPoint(x: 60, y: 90), with: nil), "and past the shown box, offset \(offset)")
            XCTAssertTrue(node.hitTest(CGPoint(x: 60, y: 40), with: nil) === child, "contracted surface admits hits inside shrunk padding edge, offset \(offset)")
        }
        scroll.contentOffset.y = 0
        scroll.layoutIfNeeded()
        node.layoutResize = .zero; node.applyTransform(); node.applySurface()
        XCTAssertNil(scroll.layer.mask, "and its bounds and radius clip again when it ends")
        XCTAssertEqual(scroll.layer.cornerRadius, 16)
        XCTAssertTrue(scroll.clipsToBounds)
        borderOverGround(try shot()(10, 10), "after a layout transition")

        // Removing border-radius while keeping a border: the scroll view's bounds are the square padding edge.
        p.apply(wireBatch([look(["border_width": 8.0, "border_color_top": [0, 255, 0, 128]])]))
        at = try shot()
        XCTAssertNil(scroll.layer.mask, "a square bordered scroller clips with its bounds")
        XCTAssertEqual(scroll.layer.cornerRadius, 0)
        borderOverGround(at(4, 60), "translucent border keeps showing ground after radius removal")
        XCTAssertEqual(at(10, 60), red, "child shows inside square padding edge")
        XCTAssertTrue(node.hitTest(CGPoint(x: 4, y: 60), with: nil) === scroll, "under square border is scroll view's")
        XCTAssertTrue(node.hitTest(CGPoint(x: 10, y: 60), with: nil) === child, "inside square padding edge hits child")

        // Borders of two widths make the padding edge's corner an ellipse, 8 by 20 round (24, 24).
        p.apply(wireBatch([look(["border_radius": 24.0, "border_width": 4.0, "border_width_left": 16.0, "border_color_top": [0, 0, 0, 0]])]))
        at = try shot()
        XCTAssertEqual(at(18, 6), blue, "outside the ellipse, inside the padding box and the box's curve")
        XCTAssertEqual(at(22, 12), red, "inside it")
        // The top and bottom borders differ: the edge is the node's, top down.
        p.apply(wireBatch([look(["border_radius": 24.0, "border_width": 2.0, "border_width_top": 20.0, "border_color_top": [0, 0, 0, 0]])]))
        at = try shot()
        XCTAssertEqual(at(60, 12), blue, "under the top border")
        XCTAssertEqual(at(60, 24), red)
        XCTAssertEqual(at(60, 108), red, "to the bottom border, which is thin")
        XCTAssertEqual(at(60, 119), blue)
        // A border wider than the radius leaves the padding edge square.
        p.apply(wireBatch([look(["border_radius": 6.0, "border_width": 8.0, "border_color_top": [0, 0, 0, 0]])]))
        at = try shot()
        XCTAssertEqual(at(9, 9), red)
        XCTAssertEqual(at(6, 6), blue)

        p.apply(wireBatch([look(["border_radius": 8.0, "corner_shape": ["apple", "apple", "apple", "apple"]])]))
        _ = try shot()
        XCTAssertNil(scroll.layer.mask, "the border gone, the layer's radius again")
        XCTAssertEqual(scroll.layer.cornerRadius, 8, "a new radius")
        XCTAssertEqual(scroll.layer.cornerCurve, .continuous)
        XCTAssertEqual(scroll.zoomScale, 2, "the zoom is kept")

        // One hidden axis (`clipsItself`) with a border still clips scrolled content to its padding edge.
        p.apply(wireBatch([look(["border_radius": 24.0, "border_width": 8.0, "border_color_top": [0, 255, 0, 128]], x: "hidden")]))
        at = try shot()
        XCTAssertFalse(node.clipsToBounds, "its scroll view at the padding box is its one clip")
        XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 104, height: 104), "self-clipping border box still clips scrolled content to its padding edge")
        XCTAssertNil(scroll.layer.mask)
        borderOverGround(at(4, 60), "hidden/auto border keeps child out from under border")
        XCTAssertTrue(node.hitTest(CGPoint(x: 4, y: 60), with: nil) === scroll)
        XCTAssertEqual(scroll.zoomScale, 1, "a scroller that scrolls one axis has no zoom")

        p.apply(wireBatch([look(["border_radius_top_left": 24.0, "border_radius_top_right": 24.0])]))
        _ = try shot()
        XCTAssertEqual(scroll.layer.cornerRadius, 24)
        XCTAssertEqual(scroll.layer.maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner], "only the corners that have it")
        XCTAssertEqual(scroll.layer.cornerCurve, .circular)

        p.apply(wireBatch([look(["border_radius": 24.0]), ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 30, "h": 120]]))
        _ = try shot()
        XCTAssertEqual(scroll.layer.cornerRadius, 15, "reduced with the box")
        XCTAssertEqual(scroll.layer.maskedCorners, all)
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 0, "y": 0, "w": 120, "h": 120]]))
        _ = try shot()
        XCTAssertEqual(scroll.layer.cornerRadius, 24)

        node.setReach(UIEdgeInsets(top: 20, left: 0, bottom: 0, right: 0))
        XCTAssertEqual(scroll.layer.cornerRadius, 0, "a scroll view drawn past the box has its corners elsewhere")
        node.setReach(.zero)
        XCTAssertEqual(scroll.layer.cornerRadius, 24)

        p.apply(wireBatch([look(["border_radius_top_left": 18.0, "border_radius_top_right": 4.0])]))
        at = try shot()
        XCTAssertEqual(scroll.layer.cornerRadius, 0, "corners that differ need a path")
        XCTAssertNotNil(scroll.layer.mask, "differing corners mask the scroll view")
        XCTAssertEqual(at(2, 2), clear, "top-left radius 18 clips outside its curve")
        XCTAssertEqual(at(117, 2), red, "top-right radius 4 stays inside its curve")
        XCTAssertEqual(at(2, 117), red, "bottom-left radius 0 stays square")
        // `scroll.bounds.origin` may be non-zero after the zoom + resize above; test in both node and scroll bounds coordinates.
        let origin = scroll.bounds.origin
        XCTAssertTrue(scroll.hitTest(CGPoint(x: origin.x + 2, y: origin.y + 2), with: nil) === scroll, "clipped corner is the scroll view's, not the child's")
        XCTAssertTrue(scroll.hitTest(CGPoint(x: origin.x + 60, y: origin.y + 60), with: nil) === child)

        // Differing corners with a translucent border clip to the padding edge while scrolled.
        p.apply(wireBatch([look(["border_radius_top_left": 28.0, "border_radius_top_right": 8.0,
                                 "border_width": 6.0, "border_color_top": [0, 255, 0, 128]])]))
        for offset: CGFloat in [0, 40] {
            scroll.contentOffset.y = offset
            at = try shot()
            borderOverGround(at(10, 10), "top-left 28 with 6 border clips child at (10, 10), offset \(offset)")
            XCTAssertEqual(at(112, 8), red, "top-right 8 with 6 border leaves radius 2 inner curve, offset \(offset)")
            XCTAssertEqual(at(8, 112), red, "bottom-left 0 with 6 border stays square inside border, offset \(offset)")
            XCTAssertTrue(node.hitTest(CGPoint(x: 10, y: 10), with: nil) === scroll, "under border is scroll view's, offset \(offset)")
            XCTAssertTrue(node.hitTest(CGPoint(x: 60, y: 60), with: nil) === child, "inside padding edge hits child, offset \(offset)")
        }
        scroll.contentOffset.y = 0

        // Elliptical corners: 50% on a 120×60 box is a 60×30 ellipse; (10, 10) lies outside ((50/60)^2 + (20/30)^2 = 1.14 > 1), (20, 14) inside.
        p.apply(wireBatch([look(["border_radius": ["pct": 50.0]]), ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 120, "h": 60]]))
        at = try shot()
        XCTAssertEqual(scroll.layer.cornerRadius, 0, "elliptical corners use a path")
        XCTAssertNotNil(scroll.layer.mask)
        XCTAssertEqual(at(10, 10), clear, "outside the 60×30 ellipse")
        XCTAssertEqual(at(20, 14), red, "inside the 60×30 ellipse")
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 0, "y": 0, "w": 120, "h": 120]]))

        // Non-Apple corner-shape: bevel (superellipse K = 0) of radius 24 cuts x + y < 24; (10, 10) is outside a bevel (10+10=20<24) though inside a circle.
        p.apply(wireBatch([look(["border_radius": 24.0, "corner_shape": [0.0, 0.0, 0.0, 0.0]])]))
        at = try shot()
        XCTAssertEqual(scroll.layer.cornerRadius, 0, "non-Apple corner-shape uses a path")
        XCTAssertNotNil(scroll.layer.mask)
        XCTAssertEqual(at(10, 10), clear, "outside the bevel diagonal")
        XCTAssertEqual(at(15, 15), red, "inside the bevel diagonal")

        // A default material popover with a non-Apple corner-shape drops glass and uses the bevel padding-edge mask.
        p.apply(wireBatch([
            ["op": "props", "id": 2, "set": ["defaultSurface": "true", "popover": "auto", "defaultSurfaceRadius": "16"]],
            look(["border_radius": 24.0, "corner_shape": [0.0, 0.0, 0.0, 0.0]]),
        ]))
        node.isHidden = false // as open: a closed popover shows nothing
        at = try shot()
        XCTAssertNil(node.materialView, "non-Apple corner-shape declines the default glass surface")
        XCTAssertNotNil(scroll.layer.mask, "and clips the scroller with the bevel path")
        XCTAssertEqual(at(10, 10), clear, "default surface bevel clips outside its diagonal")
        XCTAssertEqual(at(15, 15), red, "default surface bevel keeps inside its diagonal")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["defaultSurface": "false"]]]))

        p.apply(wireBatch([look(["border_radius": 24.0], x: "hidden")]))
        _ = try shot()
        XCTAssertTrue(node.clipsToBounds, "one axis hidden: the box's own layer clips")
        XCTAssertEqual(node.layer.cornerRadius, 24)
        XCTAssertEqual(try XCTUnwrap(node.scroll).layer.cornerRadius, 0, "and its scroll view needs no corner")
        XCTAssertNil(try XCTUnwrap(node.scroll).layer.mask)
    }

    /// UIKit's scroll indicators lie at the scroll view's edge (expo/exact#1442). A bordered scroller's scroll view
    /// sits at its padding box (expo/exact#1947), so they are inside the padding edge with the insets they had, on
    /// both axes, under a mask too and through a layout transition, and D14's writer adds no floor. So under a
    /// transparent border each indicator's ink shows, inside the padding edge.
    func testAScrollersIndicatorsKeepInsideItsPaddingEdge() throws {
        // Below the screen's top band, whose depth UIKit would add to the vertical indicator's insets.
        let p = Presenter(), window = UIWindow(frame: CGRect(x: 0, y: 200, width: 200, height: 200))
        defer { window.isHidden = true }
        p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
        func look(_ rows: [String: Any]) -> [String: Any] {
            ["op": "style", "id": 2, "style": rows.merging(["overflow_x": "auto", "overflow_y": "auto", "border_color_top": [0, 0, 0, 0],
                                                             "background_color": [0, 0, 255, 255]]) { a, _ in a }]
        }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"], ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "style": ["background_color": [255, 0, 0, 255]]],
            look(["border_radius": 24.0]),
            ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 200], ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 120, "h": 120],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 400, "h": 400], ["op": "content", "id": 2, "w": 400, "h": 400],
        ]))
        let node = try XCTUnwrap(p.views[2]), child = try XCTUnwrap(p.views[3]), scroll = try XCTUnwrap(node.scroll)
        // Insets it already has, as a keyboard or a page band gives them.
        let had = (vertical: UIEdgeInsets(top: 5, left: 0, bottom: 7, right: 0), horizontal: UIEdgeInsets(top: 0, left: 3, bottom: 0, right: 9))
        scroll.verticalScrollIndicatorInsets = had.vertical
        scroll.horizontalScrollIndicatorInsets = had.horizontal
        func insets(_ border: UIEdgeInsets, _ message: String) {
            window.layoutIfNeeded()
            XCTAssertEqual(scroll.verticalScrollIndicatorInsets, had.vertical.adding(border), message)
            XCTAssertEqual(scroll.horizontalScrollIndicatorInsets, had.horizontal.adding(border), message)
        }
        /// UIKit's two indicators, shown, as rects of the node: the taller one is the vertical.
        func indicators() throws -> (vertical: CGRect, horizontal: CGRect) {
            scroll.flashScrollIndicators()
            window.layoutIfNeeded()
            let bars = scroll.subviews.filter { String(describing: type(of: $0)) == "_UIScrollViewScrollIndicator" }
            XCTAssertEqual(bars.count, 2, "\(scroll.subviews)")
            for bar in bars { bar.layer.removeAllAnimations(); bar.alpha = 1 }
            let rects = bars.map { node.convert($0.bounds, from: $0) }
            return (try XCTUnwrap(rects.first { $0.height > $0.width }), try XCTUnwrap(rects.first { $0.width > $0.height }))
        }
        /// The node as its layers draw it, 120 points square at 1x: the pixel at a point.
        func shot() throws -> (CGPoint) -> [UInt8] {
            node.layer.displayIfNeeded(); child.layer.displayIfNeeded()
            let context = try XCTUnwrap(CGContext(data: nil, width: 120, height: 120, bitsPerComponent: 8, bytesPerRow: 480,
                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            // A bitmap's rows run top down and its context's y bottom up: the layer is drawn top down into it.
            context.translateBy(x: 0, y: 120); context.scaleBy(x: 1, y: -1)
            node.layer.render(in: context)
            let bytes = Array(UnsafeBufferPointer(start: try XCTUnwrap(context.data).assumingMemoryBound(to: UInt8.self), count: 120 * 480))
            return { at in Array(bytes[(Int(at.y) * 480 + Int(at.x) * 4)..<(Int(at.y) * 480 + Int(at.x) * 4 + 4)]) }
        }
        let red: [UInt8] = [255, 0, 0, 255], blue: [UInt8] = [0, 0, 255, 255]
        insets(.zero, "no border: as they were")
        // Mid-range on both axes, where each indicator is clear of the corners' curves.
        scroll.contentOffset = CGPoint(x: 140, y: 140)
        var bars = try indicators()
        XCTAssertGreaterThan(bars.vertical.maxX, 112, "with no border the vertical indicator is at the box's edge")
        XCTAssertGreaterThan(bars.horizontal.maxY, 112, "and the horizontal one at its foot")

        // An 8 point transparent border: the padding box is 104 points square from (8, 8).
        p.apply(wireBatch([look(["border_radius": 24.0, "border_width": 8.0])]))
        insets(.zero, "none more at the padding box")
        let padding = CGRect(x: 8, y: 8, width: 104, height: 104)
        let edge = BorderPaint.roundedRect(padding, Array(repeating: CGSize(width: 16, height: 16), count: 4))
        for offset in [CGPoint.zero, CGPoint(x: 140, y: 140), CGPoint(x: 280, y: 280)] {
            scroll.contentOffset = offset
            bars = try indicators()
            XCTAssertTrue(padding.contains(bars.vertical), "the vertical indicator is inside the padding box at \(offset): \(bars.vertical)")
            XCTAssertTrue(padding.contains(bars.horizontal), "the horizontal indicator is inside the padding box at \(offset): \(bars.horizontal)")
        }
        scroll.contentOffset = CGPoint(x: 140, y: 140)
        bars = try indicators()
        let at = try shot()
        for (name, bar) in [("vertical", bars.vertical), ("horizontal", bars.horizontal)] {
            for corner in [CGPoint(x: bar.minX, y: bar.minY), CGPoint(x: bar.maxX, y: bar.minY), CGPoint(x: bar.maxX, y: bar.maxY), CGPoint(x: bar.minX, y: bar.maxY)] {
                XCTAssertTrue(edge.contains(corner), "the \(name) indicator is inside the padding edge: \(bar)")
            }
            let ink = at(CGPoint(x: bar.midX, y: bar.midY))
            XCTAssertNotEqual(ink, red, "the \(name) indicator's ink shows over the child at \(bar)")
            XCTAssertNotEqual(ink, blue, "and is not cut to the ground")
        }
        XCTAssertEqual(at(CGPoint(x: 60, y: 60)), red, "the child shows where no indicator is")
        XCTAssertEqual(at(CGPoint(x: 116, y: 60)), blue, "and the transparent border shows the ground, with no indicator in it")
        XCTAssertEqual(at(CGPoint(x: 60, y: 116)), blue)

        // Borders of other widths, and a layout transition, which masks at the same edge.
        p.apply(wireBatch([look(["border_radius": 24.0, "border_width": 4.0, "border_width_left": 16.0])]))
        insets(.zero, "the new widths, masked at the padding box")
        node.layoutResize = CGSize(width: 0, height: 20); node.applyTransform(); node.applySurface()
        insets(.zero, "kept through a layout transition")
        let surfaceMask = try XCTUnwrap(scroll.layer.mask)
        p.apply(wireBatch([look(["border_radius": 24.0, "border_width": 2.0, "border_width_top": 12.0, "border_width_right": 6.0])]))
        insets(.zero, "new widths while the surface owns the mask")
        XCTAssertTrue(scroll.layer.mask === surfaceMask)
        p.apply(wireBatch([look(["border_radius": 24.0])]))
        insets(.zero, "the border removed while the surface owns the mask")
        var during = ScrollInsetsIOS.Rows()
        during.verticalIndicator = [5, 0, 7, 0]; during.horizontalIndicator = [0, 9, 0, 3]
        ScrollInsetsIOS.write(scroll, in: window, terms: .init(), rows: during)
        let bare = (vertical: scroll.verticalScrollIndicatorInsets, horizontal: scroll.horizontalScrollIndicatorInsets)
        /// What D14's writer writes under a padding mask: each inset at least the mask's depth on its edge, none at
        /// the padding box.
        func floored(_ written: UIEdgeInsets) -> UIEdgeInsets {
            let mask = scroll.paddingInset
            return UIEdgeInsets(top: max(written.top, mask.top), left: max(written.left, mask.left),
                                bottom: max(written.bottom, mask.bottom), right: max(written.right, mask.right))
        }
        p.apply(wireBatch([look(["border_radius": 24.0, "border_width": 4.0, "border_width_left": 16.0])]))
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets, floored(bare.vertical), "the mask's change writes the insets again, its depth a floor")
        XCTAssertEqual(scroll.horizontalScrollIndicatorInsets, floored(bare.horizontal))
        ScrollInsetsIOS.write(scroll, in: window, terms: .init(), rows: during)
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets, floored(bare.vertical), "once, however often it writes")
        XCTAssertTrue(scroll.layer.mask === surfaceMask)
        node.layoutResize = .zero; node.applyTransform(); node.applySurface()
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets, floored(bare.vertical), "and after the surface")
        XCTAssertEqual(scroll.horizontalScrollIndicatorInsets, floored(bare.horizontal))

        // D14's writer writes the insets whole: the same rows, with the border and without.
        p.apply(wireBatch([look(["border_radius": 24.0])]))
        insets(.zero, "the border gone: as they were")
        XCTAssertNil(scroll.layer.mask)
        var rows = ScrollInsetsIOS.Rows()
        rows.verticalIndicator = [5, 0, 7, 0]; rows.horizontalIndicator = [0, 9, 0, 3]
        ScrollInsetsIOS.write(scroll, in: window, terms: .init(), rows: rows)
        let written = (vertical: scroll.verticalScrollIndicatorInsets, horizontal: scroll.horizontalScrollIndicatorInsets)
        p.apply(wireBatch([look(["border_radius": 24.0, "border_width": 8.0])]))
        ScrollInsetsIOS.write(scroll, in: window, terms: .init(), rows: rows)
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets, floored(written.vertical), "the border's widths are the writer's floor")
        XCTAssertEqual(scroll.horizontalScrollIndicatorInsets, floored(written.horizontal))
        ScrollInsetsIOS.write(scroll, in: window, terms: .init(), rows: rows)
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets, floored(written.vertical), "once, however often it writes")
        p.apply(wireBatch([look(["border_radius": 24.0])]))
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets, written.vertical, "and the border gone leaves what it wrote")
        XCTAssertEqual(scroll.horizontalScrollIndicatorInsets, written.horizontal)
        bars = try indicators()
        XCTAssertGreaterThan(bars.vertical.maxX, 112, "the indicators are back at the box's edge")
        XCTAssertGreaterThan(bars.horizontal.maxY, 112)
    }

    /// A drawn box (for example one with a dashed border) sets no layer `cornerRadius`, so
    /// clipping overflow with four equal circular radii builds a uniform rounded mask outline
    /// instead of clipping children square, while keeping that outline off flying views.
    func testDrawnBoxWithFourEqualRadiiClipsChildrenRoundedAndSkipsMaskInFlight() throws {
        let p = Presenter()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        let dashed: [String: Any] = [
            "background_color": [255, 255, 255, 255],
            "border_radius": 32.0,
            "border_width": 2.0,
            "border_color_top": [0, 0, 0, 255],
            "border_style_top": "dashed", "border_style_right": "dashed",
            "border_style_bottom": "dashed", "border_style_left": "dashed",
            "overflow_x": "hidden", "overflow_y": "hidden",
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["background_color": [0, 255, 0, 255]]],
            ["op": "create", "id": 2, "kind": "view", "style": dashed],
            ["op": "create", "id": 3, "kind": "view", "style": ["background_color": [255, 0, 0, 255]]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 20.0, "y": 20.0, "w": 120.0, "h": 120.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 120.0, "h": 120.0],
        ]))
        let root = try XCTUnwrap(p.views[1])
        let box = try XCTUnwrap(p.views[2])
        window.layoutIfNeeded()
        box.layer.displayIfNeeded()
        XCTAssertTrue(box.boxDrawn, "dashed border is drawn in draw(_:)")
        XCTAssertEqual(box.layer.cornerRadius, 0, "drawn box leaves layer.cornerRadius at 0")
        XCTAssertNotNil(box.layer.mask, "four equal radii on a drawn overflow-clipping box get a rounded mask")

        func rgb(at point: CGPoint) throws -> [Int] {
            let bitmap = try XCTUnwrap(Bitmap.blank(width: 200, height: 200))
            Capture.draw(root, scale: 1, into: bitmap)
            let bytes = try XCTUnwrap(bitmap.bytes).assumingMemoryBound(to: UInt8.self)
            let offset = (Int(point.y) * bitmap.bytesPerRow) + Int(point.x) * 4
            return [Int(bytes[offset]), Int(bytes[offset + 1]), Int(bytes[offset + 2])]
        }
        // Inside the clipped corner of the 120x120 box at (20,20) with r=32: (22,22) lies outside the arc.
        XCTAssertEqual(try rgb(at: CGPoint(x: 22, y: 22)), [0, 255, 0], "corner outside rounded radius is clipped to background")
        XCTAssertEqual(try rgb(at: CGPoint(x: 80, y: 80)), [255, 0, 0], "center shows red child")

        // With an outer shadow (`clipBox != nil`), the mask clips `clipBox.layer`.
        var shadowed = dashed
        shadowed["box_shadow"] = [["o": [0, 4], "b": 8, "s": 0, "c": [0, 0, 0, 80]]]
        p.apply(wireBatch([["op": "style", "id": 2, "style": shadowed]]))
        window.layoutIfNeeded()
        box.layer.displayIfNeeded()
        let clipBox = try XCTUnwrap(box.clipBox)
        XCTAssertEqual(clipBox.layer.cornerRadius, 0)
        XCTAssertNotNil(clipBox.layer.mask, "shadowed drawn box clips its clipBox rounded")

        // While flying, a uniform-corner outline stays off so the flight's own radius owns the corners.
        box.flightLook = FlightLook(image: box.bounds, contentClip: box.bounds)
        XCTAssertNil(box.shapedOutline(), "flight keeps uniform outline off")
        box.flightLook = nil
        XCTAssertNotNil(box.shapedOutline(), "after flight ends, uniform outline returns")
    }
}
#endif
