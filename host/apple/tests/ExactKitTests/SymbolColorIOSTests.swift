// LLP 1081 stage 2: page symbols take computed color; native faces keep their control tint.
#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactControls

final class SymbolColorIOSTests: XCTestCase {
    private var window: UIWindow!
    override func tearDown() { window?.isHidden = true; window = nil }

    private let red: [Double] = [232, 28, 36, 255]
    private let tint: [String: Any] = ["sys": "@tint", "c": [[0, 136, 255, 255], [0, 145, 255, 255]]]
    private let teal: [Any] = [[48, 176, 199, 255], [64, 200, 224, 255]]
    private let pink: [Any] = [[173, 20, 87, 255], [244, 143, 177, 255]]

    /// A root whose accent is red, holding star symbols.
    private func presenter(_ images: [(Int, Bool, [String: Any])]) -> Presenter {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 300))
        window.overrideUserInterfaceStyle = .light
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        var ops: [[String: Any]] = [["op": "create", "id": 1, "kind": "view", "props": [:], "handlers": [], "style": ["accent_color": red]],
                                    ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0]]
        for (id, written, style) in images {
            var props: [String: Any] = ["imageSource": "symbol:star", "symbolName": "star"]
            if written { props["symbolColorWritten"] = "1" }
            ops.append(["op": "create", "id": id, "kind": "image", "props": props, "handlers": [], "style": ["font_size": 17].merging(style) { $1 }])
            ops.append(["op": "frame", "id": id, "x": 0.0, "y": 0.0, "w": 24.0, "h": 24.0])
        }
        ops += [["op": "children", "id": 1, "ids": images.map { $0.0 }], ["op": "roots", "ids": [1]]]
        p.apply(wireBatch(ops))
        return p
    }
    private func assertInk(_ p: Presenter, _ id: UInt32, _ expected: [Double], _ message: String = "",
                           file: StaticString = #filePath, line: UInt = #line) throws {
        let node = try XCTUnwrap(p.views[id])
        XCTAssertTrue(node.hasSymbol, "node \(id) draws a symbol", file: file, line: line)
        node.layoutSymbol()
        let frame = node.symbolView?.frame ?? node.symbolLayer?.frame ?? node.bounds
        // An SF Symbol keeps ink outside its CGImage; compare its rendering with a native twin.
        let color = UIColor(red: expected[0] / 255, green: expected[1] / 255, blue: expected[2] / 255, alpha: expected[3] / 255)
        let reference = UIImageView(image: try XCTUnwrap(node.image).withTintColor(color, renderingMode: .alwaysOriginal))
        reference.frame = frame
        reference.contentMode = .scaleAspectFit
        let base = SymbolMeasure.configuration(points: node.number("font_size", 17), weight: node.number("font_weight", 400))
        reference.preferredSymbolConfiguration = node.style["symbol_rendering"]?.string == "hierarchical"
            ? base.applying(UIImage.SymbolConfiguration(hierarchicalColor: color)) : base
        (node.symbolView?.superview ?? node).addSubview(reference)
        defer { reference.removeFromSuperview() }
        for (got, want) in zip(try symbolInkChannels(node), try symbolInkChannels(reference)) {
            XCTAssertEqual(got, want, accuracy: 2, message, file: file, line: line)
        }
    }

    private func picture(_ image: UIImage?) throws -> Data {
        let data = try XCTUnwrap(image?.pngData())
        let cg = try XCTUnwrap(UIImage(data: data)?.cgImage)
        XCTAssertTrue(CapturePixels.hasPaint(BorderParity.pixels(cg).2), "the projected segment draws")
        return data
    }

    func testAWrittenColourIsTheSymbolsInk() throws {
        let p = presenter([(2, true, ["text_color": tint]), (3, true, ["text_color": pink]), (4, false, ["text_color": pink]),
                           (5, true, ["text_color": pink, "tint_color": teal])])
        XCTAssertNotNil(try XCTUnwrap(p.views[2]).symbolInk)
        try assertInk(p, 2, red, "`color=\"AccentColor\"`: the accent")
        try assertInk(p, 3, [173, 20, 87, 255], "a token's colour")
        try assertInk(p, 4, [173, 20, 87, 255], "computed colour is inherited")
        try assertInk(p, 5, [173, 20, 87, 255], "raster tint is ignored on a symbol")
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["symbolColorWritten": "1"], "clear": []]]))
        try assertInk(p, 4, [173, 20, 87, 255], "written later")
        p.apply(wireBatch([["op": "props", "id": 4, "set": [:], "clear": ["symbolColorWritten"]]]))
        try assertInk(p, 4, [173, 20, 87, 255], "provenance does not change computed colour")
        p.apply(wireBatch([["op": "style", "id": 4, "style": ["font_size": 17, "text_color": teal]]]))
        try assertInk(p, 4, [48, 176, 199, 255], "a live colour change repaints the installed image")
    }

    /// An SF Symbol its configuration colours (a palette with colours, hierarchical, multicolour) is drawn as
    /// configured, with no ink over its image, which would flatten its layers to one colour; the written `color`
    /// is its view's tint, which a multicolour symbol's tinted layers take. An empty palette colours nothing, so
    /// the `color` is the ink.
    func testASymbolItsConfigurationColoursHasNoInkOverIt() throws {
        let palette: [Any] = [[255, 255, 255, 255], [88, 86, 214, 255]]
        let p = presenter([(2, true, ["text_color": pink, "symbol_rendering": "palette", "symbol_palette": palette]),
                           (3, true, ["text_color": pink, "symbol_rendering": "multicolor"]),
                           (4, true, ["text_color": pink, "symbol_rendering": "hierarchical"]),
                           (5, true, ["text_color": pink, "symbol_rendering": "palette", "symbol_palette": [Any]()])])
        for id: UInt32 in [2, 3, 4] {
            let node = try XCTUnwrap(p.views[id]), layer = try XCTUnwrap(node.symbolLayer)
            XCTAssertNil(node.symbolView, "static symbol \(id) renders in SymbolLayer without a UIImageView")
            XCTAssertNotNil(layer.contents, "symbol \(id) rendered pixels")
            let tint = try XCTUnwrap(layer.resolvedTint?.resolvedColor(with: node.traitCollection))
            var (r, g, b, a) = (CGFloat(0), CGFloat(0), CGFloat(0), CGFloat(0))
            XCTAssertTrue(tint.getRed(&r, green: &g, blue: &b, alpha: &a))
            for (got, want) in zip([r, g, b, a].map { Double($0 * 255) }, [173.0, 20, 87, 255]) {
                XCTAssertEqual(got, want, accuracy: 1, "symbol \(id)'s resolved tint is the written colour")
            }
        }
        try assertInk(p, 5, [173, 20, 87, 255], "an empty palette's symbol is inked in the written colour")
    }

    func testComputedSymbolColorsInASnapshot() throws {
        let label: [String: Any] = ["sys": "labelColor", "c": [[0, 0, 0, 255], [255, 255, 255, 255]]]
        let p = presenter([(2, false, ["text_color": label]), (3, false, ["text_color": pink]),
                           (4, false, ["text_color": teal, "symbol_rendering": "hierarchical"])])
        window.overrideUserInterfaceStyle = .light
        p.viewport.backgroundColor = .systemBackground
        for (index, id) in [2, 3, 4].enumerated() {
            p.apply(wireBatch([["op": "frame", "id": id, "x": 20 + index * 90, "y": 40, "w": 60, "h": 60]]))
        }
        p.viewport.layoutIfNeeded()
        let picture = UIGraphicsImageRenderer(bounds: p.viewport.bounds).image { p.viewport.layer.render(in: $0.cgContext) }
        let attachment = XCTAttachment(image: picture)
        attachment.name = "Computed symbol color"
        attachment.lifetime = .keepAlways
        add(attachment)
        try assertInk(p, 3, [173, 20, 87, 255])
    }

    func testChangingHierarchicalInkKeepsTheImageAndItsReplacementIdentity() throws {
        let p = presenter([(2, false, ["text_color": pink, "symbol_rendering": "hierarchical", "symbol_effect": "replace"])])
        let node = try XCTUnwrap(p.views[2]), leaf = try XCTUnwrap(node.symbolView)
        let key = node.symbolKey, generation = node.loadGeneration, original = node.image
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["font_size": 17, "text_color": teal, "symbol_rendering": "hierarchical", "symbol_effect": "replace"]]]))
        try assertInk(p, 2, [48, 176, 199, 255])
        XCTAssertEqual(node.symbolKey, key)
        XCTAssertEqual(node.loadGeneration, generation)
        XCTAssertTrue(node.image === original, "paint changes do not replace the glyph")
        let ink = UIImage.SymbolConfiguration(hierarchicalColor: try XCTUnwrap(node.symbolInk))
        let config = try XCTUnwrap(leaf.preferredSymbolConfiguration)
        XCTAssertTrue(config.isEqual(config.applying(ink)))
    }

    func testProjectedSegmentsRedrawPaletteAndInheritedHierarchicalTint() throws {
        let p = presenter([])
        defer { p.reset() }
        var ops: [[String: Any]] = [
            ["op": "create", "id": 100, "kind": "view", "props": ["accessibilityRole": "tablist"]],
            ["op": "frame", "id": 100, "x": 0, "y": 0, "w": 300, "h": 40]]
        for id in [102, 104] {
            ops += [
                ["op": "create", "id": id, "kind": "button", "props": ["accessibilityRole": "tab", "accessibilityLabel": "Cloud"], "handlers": ["press"]],
                ["op": "create", "id": id + 1, "kind": "image", "props": ["imageSource": "symbol:sf/cloud.sun.fill", "symbolName": "cloud.sun.fill"],
                 "style": ["font_size": 24, "symbol_rendering": "palette", "symbol_palette": [[255, 0, 0, 255], [0, 0, 255, 255]]]],
                ["op": "frame", "id": id + 1, "x": 0, "y": 0, "w": 32, "h": 32],
                ["op": "children", "id": id, "ids": [id + 1]]]
        }
        ops += [["op": "children", "id": 100, "ids": [102, 104]], ["op": "children", "id": 1, "ids": [100]]]
        p.apply(wireBatch(ops, segments: [segmented(100, [102, 104])]))
        let control = try XCTUnwrap(p.segments.control(of: 100)), icon = try XCTUnwrap(p.views[103])
        let glyph = icon.image, before = try picture(control.imageForSegment(at: 0))
        p.apply(wireBatch([["op": "style", "id": 103, "style": ["font_size": 24, "symbol_rendering": "palette",
            "symbol_palette": [[0, 255, 0, 255], [255, 0, 255, 255]]]]]))
        XCTAssertTrue(icon.image === glyph, "paint preserves the page glyph")
        XCTAssertNotEqual(try picture(control.imageForSegment(at: 0)), before, "the projected palette changes")
        p.apply(wireBatch([["op": "style", "id": 103, "style": ["font_size": 24, "symbol_rendering": "hierarchical"]]]))
        let hierarchical = icon.image
        try XCTUnwrap(p.views[100]).tintColor = .red
        p.segments.sync()
        let red = try picture(control.imageForSegment(at: 0))
        try XCTUnwrap(p.views[100]).tintColor = .blue
        p.segments.sync()
        XCTAssertTrue(icon.image === hierarchical)
        XCTAssertNotEqual(try picture(control.imageForSegment(at: 0)), red, "native inherited tint repaints hierarchical segments")
    }

    /// A projected segment made again while UIKit dims tints keeps its palette as written: UIKit
    /// keeps the image as made, and nothing makes it again when the dimming ends
    func testAProjectedSegmentMadeWhileDimmedKeepsItsPalette() throws {
        let p = presenter([])
        defer { p.reset() }
        var ops: [[String: Any]] = [
            ["op": "create", "id": 100, "kind": "view", "props": ["accessibilityRole": "tablist"]],
            ["op": "frame", "id": 100, "x": 0, "y": 0, "w": 300, "h": 40]]
        for id in [102, 104] {
            ops += [
                ["op": "create", "id": id, "kind": "button", "props": ["accessibilityRole": "tab", "accessibilityLabel": "Cloud"], "handlers": ["press"]],
                ["op": "create", "id": id + 1, "kind": "image", "props": ["imageSource": "symbol:sf/cloud.sun.fill", "symbolName": "cloud.sun.fill"],
                 "style": ["font_size": 24, "symbol_rendering": "palette", "symbol_palette": [[255, 0, 0, 255], [0, 0, 255, 255]]]],
                ["op": "frame", "id": id + 1, "x": 0, "y": 0, "w": 32, "h": 32],
                ["op": "children", "id": id, "ids": [id + 1]]]
        }
        ops += [["op": "children", "id": 100, "ids": [102, 104]], ["op": "children", "id": 1, "ids": [100]]]
        p.apply(wireBatch(ops, segments: [segmented(100, [102, 104])]))
        let control = try XCTUnwrap(p.segments.control(of: 100))
        let before = try picture(control.imageForSegment(at: 0))
        p.viewport.tintAdjustmentMode = .dimmed
        p.segments.sync()
        p.viewport.tintAdjustmentMode = .automatic
        XCTAssertEqual(try picture(control.imageForSegment(at: 0)), before, "the palette as written, once the dimming ends")
    }

    /// LLP 1121 D9: a symbol a native control shows as its face keeps the
    /// control's tint. Under the same written green, hierarchical (which
    /// bakes its colour into the image's configuration): a tablist of two
    /// image tabs and a radio group of two image radios are segmented
    /// controls, whose images are made without it (`faceImage`); a one-tab
    /// tablist stays as authored, and its image, like a page symbol beside
    /// them, takes it.
    func testAProjectedSegmentKeepsTheControlsTint() throws {
        let p = presenter([])
        let style: [String: Any] = ["font_size": 17, "text_color": [0, 200, 0, 255], "symbol_rendering": "hierarchical"]
        let symbol: [String: Any] = ["imageSource": "symbol:sf/star.fill", "symbolName": "star.fill", "symbolColorWritten": "1"]
        var ops: [[String: Any]] = []
        func group(_ id: Int, _ role: String, _ member: String, _ count: Int) {
            ops.append(["op": "create", "id": id, "kind": "view", "props": ["accessibilityRole": role], "handlers": [], "style": [:]])
            ops.append(["op": "frame", "id": id, "x": 0.0, "y": Double(id), "w": 300.0, "h": 32.0])
            var members: [Int] = []
            for k in 1...count {
                let tab = id + k * 2, image = tab + 1
                ops.append(["op": "create", "id": tab, "kind": "button", "props": ["accessibilityRole": member, "accessibilityLabel": "Star \(k)"], "handlers": ["press"], "style": [:]])
                ops.append(["op": "create", "id": image, "kind": "image", "props": symbol, "handlers": [], "style": style])
                ops.append(["op": "frame", "id": image, "x": 0.0, "y": 0.0, "w": 24.0, "h": 24.0])
                ops.append(["op": "children", "id": tab, "ids": [image]])
                members.append(tab)
            }
            ops.append(["op": "children", "id": id, "ids": members])
        }
        group(100, "tablist", "tab", 2); group(200, "radiogroup", "radio", 2); group(300, "tablist", "tab", 1)
        ops.append(["op": "create", "id": 400, "kind": "image", "props": symbol, "handlers": [], "style": style])
        ops.append(["op": "frame", "id": 400, "x": 0.0, "y": 0.0, "w": 24.0, "h": 24.0])
        ops.append(["op": "children", "id": 1, "ids": [100, 200, 300, 400]])
        p.apply(wireBatch(ops, segments: [segmented(100, [102, 104]), segmented(200, [202, 204])]))
        let green = [0.0, 200.0, 0.0, 255.0]
        for id: UInt32 in [400, 303] { try assertInk(p, id, green, "\(id): a page symbol takes its written green") }
        let written = UIImage.SymbolConfiguration(hierarchicalColor: try XCTUnwrap(p.views[400]?.symbolInk))
        let pageConfig = try XCTUnwrap(p.views[400]?.symbolView?.preferredSymbolConfiguration ?? p.views[400]?.symbolLayer?.resolvedConfiguration)
        XCTAssertTrue(pageConfig.isEqual(pageConfig.applying(written)), "the symbol configures hierarchical ink")
        for owner: UInt32 in [100, 200] {
            let control = try XCTUnwrap(p.views[owner]?.subviews.first { $0 is UISegmentedControl } as? UISegmentedControl, "\(owner) projects")
            XCTAssertEqual(control.numberOfSegments, 2)
            XCTAssertNotNil(control.imageForSegment(at: 0))
            // What the installed segment was drawn from: not the page's image,
            // and made without the written green.
            let icon = try XCTUnwrap(p.views[owner + 3]), drawn = try XCTUnwrap(p.segmentHost.drawn(of: owner, segment: 0))
            XCTAssertFalse(drawn === icon.image, "\(owner): the segment is drawn from its own image")
            let face = try XCTUnwrap(drawn.symbolConfiguration)
            XCTAssertFalse(face.isEqual(face.applying(written)), "\(owner): the segment's image is made without the written green")
            XCTAssertTrue(try XCTUnwrap(icon.faceImage?.symbolConfiguration).isEqual(face), "\(owner): it is the face's")
        }
    }
}

func symbolInkChannels(_ view: UIImageView, original: Bool = false) throws -> [Double] {
    view.layoutIfNeeded()
    let source = original ? try XCTUnwrap(view.image?.cgImage) : nil
    let scale = max(1, view.traitCollection.displayScale)
    return try symbolInkChannels(layer: view.layer, bounds: view.bounds, scale: scale, source: source)
}

func symbolInkChannels(_ node: NodeView, original: Bool = false) throws -> [Double] {
    node.layoutIfNeeded()
    if let view = node.symbolView { return try symbolInkChannels(view, original: original) }
    let layer = try XCTUnwrap(node.symbolLayer, "node draws a symbol")
    let source = original ? try XCTUnwrap(layer.renderedImage?.cgImage) : nil
    let scale = max(1, node.window?.screen.scale ?? node.traitCollection.displayScale)
    return try symbolInkChannels(layer: layer, bounds: layer.bounds, scale: scale, source: source)
}

private func symbolInkChannels(layer: CALayer, bounds: CGRect, scale: CGFloat, source: CGImage?) throws -> [Double] {
    let w = source?.width ?? max(1, Int(ceil(bounds.width * scale)))
    let h = source?.height ?? max(1, Int(ceil(bounds.height * scale)))
    var bytes = [UInt8](repeating: 0, count: w * h * 4)
    let context = try XCTUnwrap(CGContext(data: &bytes, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    if let source {
        // Downsampling a path can overshoot both colour and alpha at its edges.
        context.interpolationQuality = .none
        context.draw(source, in: CGRect(x: 0, y: 0, width: w, height: h))
    } else {
        context.scaleBy(x: scale, y: scale)
        layer.render(in: context)
    }
    let at = try XCTUnwrap(stride(from: 0, to: bytes.count, by: 4).max { bytes[$0 + 3] < bytes[$1 + 3] })
    let alpha = Double(bytes[at + 3])
    XCTAssertGreaterThan(alpha, 0, "the symbol draws ink")
    return (0..<3).map { Double(bytes[at + $0]) * 255 / max(1, alpha) } + [alpha]
}
#endif
