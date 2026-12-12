// Static SF Symbols, icon paths, and bundled icon assets render into a bare
// `SymbolLayer` with a bounded raster cache on iOS (`#3312` Ask 2).
#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

final class SymbolLayerIOSTests: XCTestCase {
    private var window: UIWindow!

    override func tearDown() {
        SymbolRasterCache.shared.countLimit = 256
        SymbolRasterCache.shared.byteLimit = 8 * 1024 * 1024
        SymbolRasterCache.shared.clear()
        SymbolRasterCache.shared.resetStats()
        window?.isHidden = true
        window = nil
    }

    private func makePresenter(width: CGFloat = 320, height: CGFloat = 320) -> Presenter {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: width, height: height))
        window.overrideUserInterfaceStyle = .light
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        return p
    }

    private func countViews(_ root: UIView) -> Int {
        1 + root.subviews.reduce(0) { $0 + countViews($1) }
    }

    private func countImageViews(_ root: UIView) -> Int {
        (root is UIImageView ? 1 : 0) + root.subviews.reduce(0) { $0 + countImageViews($1) }
    }

    private func renderLayer(_ layer: CALayer, size: CGSize, scale: CGFloat) -> (width: Int, height: Int, bytes: [UInt8]) {
        let format = UIGraphicsImageRendererFormat()
        format.scale = scale
        format.opaque = false
        let img = UIGraphicsImageRenderer(size: size, format: format).image { ctx in
            layer.render(in: ctx.cgContext)
        }
        guard let cg = img.cgImage else { return (0, 0, []) }
        let (w, h, bytes) = BorderParity.pixels(cg)
        return (w, h, bytes)
    }

    private func meanChannelDiff(_ a: [UInt8], _ b: [UInt8]) -> Double {
        guard a.count == b.count, !a.isEmpty else { return 255 }
        var sum = 0
        for i in 0..<a.count { sum += abs(Int(a[i]) - Int(b[i])) }
        return Double(sum) / Double(a.count)
    }

    private func paintedPixelCount(_ bytes: [UInt8]) -> Int {
        var n = 0
        for i in stride(from: 3, to: bytes.count, by: 4) where bytes[i] > 16 { n += 1 }
        return n
    }

    // MARK: - View count & effect promotion / demotion

    func testStaticSymbolMountsSingleUIViewAndPromotesOnlyForEffects() throws {
        let p = makePresenter()
        let pathD = "M 2 2 L 22 2 L 22 22 L 2 22 Z"
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": [:], "handlers": [], "style": [:]],
            ["op": "create", "id": 2, "kind": "image", "props": ["imageSource": "symbol:star", "symbolName": "star.fill"], "handlers": [], "style": ["font_size": 24]],
            ["op": "create", "id": 3, "kind": "image", "props": ["imageSource": "symbol:plus", "symbolPath": pathD, "symbolViewBox": "0 0 24 24"], "handlers": [], "style": ["font_size": 24]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 320.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 32.0, "h": 32.0],
            ["op": "frame", "id": 3, "x": 60.0, "y": 10.0, "w": 32.0, "h": 32.0],
            ["op": "roots", "ids": [1]],
        ]))

        let sf = try XCTUnwrap(p.views[2])
        let path = try XCTUnwrap(p.views[3])
        XCTAssertNil(sf.symbolView, "static SF Symbol creates no child UIImageView")
        XCTAssertNotNil(sf.symbolLayer?.contents, "static SF Symbol renders into bare SymbolLayer")
        XCTAssertEqual(countViews(sf), 1)
        XCTAssertEqual(countImageViews(sf), 0)

        XCTAssertNil(path.symbolView, "static SVG icon path creates no child UIImageView")
        XCTAssertNotNil(path.symbolLayer?.contents, "static SVG icon path renders into bare SymbolLayer")
        XCTAssertEqual(countViews(path), 1)
        XCTAssertEqual(countImageViews(path), 0)

        // Authoring a symbol effect promotes the node to UIImageView.
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["font_size": 24, "symbol_effect": "bounce"]]]))
        XCTAssertNotNil(sf.symbolView, "authored symbol_effect promotes to UIImageView")
        XCTAssertNil(sf.symbolLayer, "promoted symbol removes its bare SymbolLayer")
        XCTAssertEqual(countViews(sf), 2)
        XCTAssertEqual(countImageViews(sf), 1)

        // Removing the symbol effect demotes cleanly back to bare SymbolLayer.
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["font_size": 24]]]))
        XCTAssertNil(sf.symbolView, "removing symbol_effect destroys child UIImageView")
        XCTAssertNotNil(sf.symbolLayer?.contents, "demoted symbol restores bare SymbolLayer")
        XCTAssertEqual(countViews(sf), 1)
        XCTAssertEqual(countImageViews(sf), 0)
    }

    // MARK: - Pixel parity across rendering modes, traits, tint dimming, and clipping

    func testPixelParityAgainstUIImageViewAcrossModesAndTraits() throws {
        let p = makePresenter()
        let tintToken: [String: Any] = ["sys": "@tint", "c": [[0, 122, 255, 255], [10, 132, 255, 255]]]
        let adaptivePink: [Any] = [[173, 20, 87, 255], [244, 143, 177, 255]]
        let blue: [Double] = [0, 122, 255, 255]
        let red: [Double] = [232, 28, 36, 255]
        let yellow: [Double] = [255, 204, 0, 255]

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": [:], "handlers": [], "style": ["accent_color": blue]],
            ["op": "create", "id": 2, "kind": "image", "props": ["imageSource": "symbol:star", "symbolName": "star.fill", "symbolColorWritten": "1"], "handlers": [],
             "style": ["font_size": 24, "text_color": adaptivePink]],
            ["op": "create", "id": 3, "kind": "image", "props": ["imageSource": "symbol:star", "symbolName": "star.fill", "symbolColorWritten": "1"], "handlers": [],
             "style": ["font_size": 24, "text_color": tintToken]],
            ["op": "create", "id": 4, "kind": "image", "props": ["imageSource": "symbol:hier", "symbolName": "star.circle.fill", "symbolColorWritten": "1"], "handlers": [],
             "style": ["font_size": 24, "text_color": blue, "symbol_rendering": "hierarchical"]],
            ["op": "create", "id": 5, "kind": "image", "props": ["imageSource": "symbol:pal", "symbolName": "cloud.sun.fill"], "handlers": [],
             "style": ["font_size": 24, "symbol_rendering": "palette", "symbol_palette": [red, yellow]]],
            ["op": "create", "id": 6, "kind": "image", "props": ["imageSource": "symbol:multi", "symbolName": "folder.badge.plus", "symbolColorWritten": "1"], "handlers": [],
             "style": ["font_size": 24, "text_color": adaptivePink, "symbol_rendering": "multicolor"]],
            ["op": "create", "id": 7, "kind": "image", "props": ["imageSource": "symbol:wifi", "symbolName": "wifi", "symbolColorWritten": "1"], "handlers": [],
             "style": ["font_size": 24, "text_color": blue, "symbol_value": 0.3]],
            ["op": "create", "id": 8, "kind": "image", "props": ["imageSource": "symbol:dir", "symbolName": "arrow.forward", "symbolColorWritten": "1"], "handlers": [],
             "style": ["font_size": 24, "text_color": blue]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6, 7, 8]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 320.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 36.0, "h": 36.0],
            ["op": "frame", "id": 3, "x": 40.0, "y": 0.0, "w": 36.0, "h": 36.0],
            ["op": "frame", "id": 4, "x": 80.0, "y": 0.0, "w": 36.0, "h": 36.0],
            ["op": "frame", "id": 5, "x": 120.0, "y": 0.0, "w": 36.0, "h": 36.0],
            ["op": "frame", "id": 6, "x": 160.0, "y": 0.0, "w": 36.0, "h": 36.0],
            ["op": "frame", "id": 7, "x": 200.0, "y": 0.0, "w": 36.0, "h": 36.0],
            ["op": "frame", "id": 8, "x": 240.0, "y": 0.0, "w": 36.0, "h": 36.0],
            ["op": "roots", "ids": [1]],
        ]))

        let scale = max(1, window.screen.scale)
        let box = CGSize(width: 36, height: 36)

        func makeReference(for node: NodeView, config: UIImage.SymbolConfiguration, tint: UIColor?, original: Bool = false) throws -> UIImageView {
            let base = try XCTUnwrap(node.image)
            let img = original ? base : (tint.map { base.withTintColor($0, renderingMode: .alwaysOriginal) } ?? base)
            let ref = UIImageView(image: img)
            ref.frame = node.symbolLayer?.frame ?? node.bounds
            ref.contentMode = .scaleAspectFit
            ref.preferredSymbolConfiguration = config
            if let tint, original { ref.tintColor = tint }
            window.addSubview(ref)
            ref.layoutIfNeeded()
            return ref
        }

        // 1. Monochrome adaptive pink (light mode)
        let n2 = try XCTUnwrap(p.views[2])
        let baseCfg = SymbolMeasure.configuration(points: 24, weight: 400)
        do {
            let lightPink = UIColor(red: 173 / 255, green: 20 / 255, blue: 87 / 255, alpha: 1)
            let ref = try makeReference(for: n2, config: baseCfg, tint: lightPink)
            defer { ref.removeFromSuperview() }
            let got = renderLayer(n2.layer, size: box, scale: scale)
            let want = renderLayer(ref.layer, size: box, scale: scale)
            XCTAssertGreaterThan(paintedPixelCount(got.bytes), 50)
            XCTAssertLessThan(meanChannelDiff(got.bytes, want.bytes), 3.0, "monochrome light parity")
        }

        // 2. Dark appearance update repaints adaptive color cleanly
        window.overrideUserInterfaceStyle = .dark
        window.layoutIfNeeded()
        n2.layoutIfNeeded()
        do {
            let darkPink = UIColor(red: 244 / 255, green: 143 / 255, blue: 177 / 255, alpha: 1)
            let ref = try makeReference(for: n2, config: baseCfg, tint: darkPink)
            defer { ref.removeFromSuperview() }
            let got = renderLayer(n2.layer, size: box, scale: scale)
            let want = renderLayer(ref.layer, size: box, scale: scale)
            XCTAssertLessThan(meanChannelDiff(got.bytes, want.bytes), 3.0, "monochrome dark appearance parity")
        }
        window.overrideUserInterfaceStyle = .light
        window.layoutIfNeeded()

        // 3. Dimmed tint adjustment dims @tint symbol but keeps explicit color vivid
        let n3 = try XCTUnwrap(p.views[3])
        let normalTintChannels = try symbolInkChannels(n3)
        p.viewport.tintAdjustmentMode = .dimmed
        window.layoutIfNeeded()
        let dimmedTintChannels = try symbolInkChannels(n3)
        XCTAssertLessThan(abs(dimmedTintChannels[0] - dimmedTintChannels[2]), 10, "dimmed @tint turns neutral grey")
        XCTAssertGreaterThan(abs(normalTintChannels[2] - dimmedTintChannels[2]), 40, "dimming noticeably desaturates blue tint")
        let explicitWhileDimmed = try symbolInkChannels(n2)
        XCTAssertEqual(explicitWhileDimmed[0], 173, accuracy: 4, "explicit color stays vivid while dimmed")
        p.viewport.tintAdjustmentMode = .automatic
        window.layoutIfNeeded()

        // 4. Hierarchical mode
        let n4 = try XCTUnwrap(p.views[4])
        do {
            let c = UIColor(red: 0, green: 122 / 255, blue: 1, alpha: 1)
            let ref = try makeReference(for: n4, config: baseCfg.applying(UIImage.SymbolConfiguration(hierarchicalColor: c)), tint: c, original: true)
            defer { ref.removeFromSuperview() }
            let got = renderLayer(n4.layer, size: box, scale: scale)
            let want = renderLayer(ref.layer, size: box, scale: scale)
            XCTAssertGreaterThan(paintedPixelCount(got.bytes), 50)
            XCTAssertLessThan(meanChannelDiff(got.bytes, want.bytes), 3.0, "hierarchical parity")
        }

        // 5. Palette mode
        let n5 = try XCTUnwrap(p.views[5])
        do {
            let c1 = UIColor(red: 232 / 255, green: 28 / 255, blue: 36 / 255, alpha: 1)
            let c2 = UIColor(red: 1, green: 204 / 255, blue: 0, alpha: 1)
            let ref = try makeReference(for: n5, config: baseCfg.applying(UIImage.SymbolConfiguration(paletteColors: [c1, c2])), tint: nil, original: true)
            defer { ref.removeFromSuperview() }
            let got = renderLayer(n5.layer, size: box, scale: scale)
            let want = renderLayer(ref.layer, size: box, scale: scale)
            XCTAssertGreaterThan(paintedPixelCount(got.bytes), 50)
            XCTAssertLessThan(meanChannelDiff(got.bytes, want.bytes), 3.0, "palette parity")
        }

        // 6. Multicolor mode preserves fixed badge color AND applies custom tint to tinted layer
        let n6 = try XCTUnwrap(p.views[6])
        do {
            let lightPink = UIColor(red: 173 / 255, green: 20 / 255, blue: 87 / 255, alpha: 1)
            let ref = try makeReference(for: n6, config: baseCfg.applying(UIImage.SymbolConfiguration.preferringMulticolor()), tint: lightPink, original: true)
            defer { ref.removeFromSuperview() }
            let got = renderLayer(n6.layer, size: box, scale: scale)
            let want = renderLayer(ref.layer, size: box, scale: scale)
            XCTAssertGreaterThan(paintedPixelCount(got.bytes), 50)
            XCTAssertLessThan(meanChannelDiff(got.bytes, want.bytes), 3.0, "multicolor parity (fixed + tinted layers)")
        }

        // 7. Variable value changes rendered pixels and matches UIImageView
        let n7 = try XCTUnwrap(p.views[7])
        let wifiLow = renderLayer(n7.layer, size: box, scale: scale)
        p.apply(wireBatch([["op": "style", "id": 7, "style": ["font_size": 24, "text_color": blue, "symbol_value": 0.9]]]))
        let wifiHigh = renderLayer(n7.layer, size: box, scale: scale)
        XCTAssertGreaterThan(meanChannelDiff(wifiLow.bytes, wifiHigh.bytes), 2.0, "variable value changes rendered bitmap")
        do {
            let c = UIColor(red: 0, green: 122 / 255, blue: 1, alpha: 1)
            let ref = try makeReference(for: n7, config: baseCfg, tint: c)
            defer { ref.removeFromSuperview() }
            let want = renderLayer(ref.layer, size: box, scale: scale)
            XCTAssertLessThan(meanChannelDiff(wifiHigh.bytes, want.bytes), 3.0, "variable value parity")
        }

        // 8. Bold Text legibilityWeight updates raster and matches bold UIImageView
        let regularBytes = renderLayer(n2.layer, size: box, scale: scale).bytes
        window.traitOverrides.legibilityWeight = .bold
        window.layoutIfNeeded()
        n2.layoutIfNeeded()
        let boldBytes = renderLayer(n2.layer, size: box, scale: scale).bytes
        XCTAssertGreaterThan(meanChannelDiff(regularBytes, boldBytes), 1.0, "Bold Text changes SF Symbol stroke weight")
        do {
            let lightPink = UIColor(red: 173 / 255, green: 20 / 255, blue: 87 / 255, alpha: 1)
            let ref = try makeReference(for: n2, config: baseCfg, tint: lightPink)
            defer { ref.removeFromSuperview() }
            let want = renderLayer(ref.layer, size: box, scale: scale)
            XCTAssertLessThan(meanChannelDiff(boldBytes, want.bytes), 3.0, "Bold Text parity with UIImageView")
        }
        window.traitOverrides.legibilityWeight = .regular
        window.layoutIfNeeded()

        // 9. RTL layoutDirection mirrors directional SF Symbols
        let n8 = try XCTUnwrap(p.views[8])
        let ltrBytes = renderLayer(n8.layer, size: box, scale: scale).bytes
        window.traitOverrides.layoutDirection = .rightToLeft
        window.layoutIfNeeded()
        n8.layoutIfNeeded()
        let rtlBytes = renderLayer(n8.layer, size: box, scale: scale).bytes
        XCTAssertGreaterThan(meanChannelDiff(ltrBytes, rtlBytes), 2.0, "RTL mirrors directional arrow.forward")
        window.traitOverrides.layoutDirection = .leftToRight
        window.layoutIfNeeded()
    }

    func testObjectFitPaddingAndRoundedCornerMasking() throws {
        let p = makePresenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": [:], "handlers": [], "style": [:]],
            ["op": "create", "id": 2, "kind": "image",
             "props": ["imageSource": "symbol:star", "symbolName": "square.fill", "symbolColorWritten": "1"],
             "handlers": [],
             "style": ["font_size": 40, "text_color": [232, 28, 36, 255], "object_fit": "cover", "border_radius": 20.0]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 320.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 40.0, "h": 40.0],
            ["op": "roots", "ids": [1]],
        ]))
        let node = try XCTUnwrap(p.views[2])
        let sl = try XCTUnwrap(node.symbolLayer)
        XCTAssertNotNil(sl.mask, "rounded corner clips static SymbolLayer with mask")
        let scale = max(1, window.screen.scale)
        let shot = renderLayer(node.layer, size: CGSize(width: 40, height: 40), scale: scale)
        // Top-left corner (0, 0) is outside radius-20 circle so alpha must be 0; center must be red.
        XCTAssertEqual(shot.bytes[3], 0, "corner pixel clipped outside border-radius")
        let cx = shot.width / 2, cy = shot.height / 2
        let centerIdx = (cy * shot.width + cx) * 4
        XCTAssertGreaterThan(shot.bytes[centerIdx + 3], 200, "center pixel is painted")
        XCTAssertGreaterThan(shot.bytes[centerIdx], 200, "center pixel is red")
    }

    // MARK: - Bounded cache hits, LRU eviction, memory warning, and presenter reset

    func testBoundedRasterCacheHitsEvictsAndClears() throws {
        SymbolRasterCache.shared.clear()
        SymbolRasterCache.shared.resetStats()
        let p = makePresenter()
        var ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "props": [:], "handlers": [], "style": [:]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 320.0],
        ]
        var ids: [Int] = []
        for i in 2...101 {
            ids.append(i)
            ops.append(["op": "create", "id": i, "kind": "image",
                        "props": ["imageSource": "symbol:star", "symbolName": "star.fill", "symbolColorWritten": "1"],
                        "handlers": [], "style": ["font_size": 20, "text_color": [0, 122, 255, 255]]])
            ops.append(["op": "frame", "id": i, "x": 0.0, "y": 0.0, "w": 24.0, "h": 24.0])
        }
        ops += [["op": "children", "id": 1, "ids": ids], ["op": "roots", "ids": [1]]]
        p.apply(wireBatch(ops))

        XCTAssertEqual(SymbolRasterCache.shared.misses, 1, "100 identical symbols rasterize once")
        XCTAssertGreaterThanOrEqual(SymbolRasterCache.shared.hits, 99, "remaining 99 symbols hit the cache")
        XCTAssertEqual(SymbolRasterCache.shared.count, 1)
        let firstCG = try XCTUnwrap(p.views[2]?.symbolLayer?.contents as AnyObject?)
        for id in UInt32(3)...UInt32(101) {
            let cg = try XCTUnwrap(p.views[id]?.symbolLayer?.contents as AnyObject?)
            XCTAssertTrue(cg === firstCG, "node \(id) shares the exact cached CGImage")
        }

        // Bounded LRU eviction under small countLimit
        SymbolRasterCache.shared.clear()
        SymbolRasterCache.shared.countLimit = 4
        let names = ["star.fill", "heart.fill", "bolt.fill", "flame.fill", "leaf.fill", "moon.fill", "sun.max.fill", "bell.fill"]
        var distinctOps: [[String: Any]] = []
        for (idx, name) in names.enumerated() {
            let id = 200 + idx
            distinctOps.append(["op": "create", "id": id, "kind": "image",
                                "props": ["imageSource": "symbol:\(name)", "symbolName": name, "symbolColorWritten": "1"],
                                "handlers": [], "style": ["font_size": 20, "text_color": [0, 122, 255, 255]]])
            distinctOps.append(["op": "frame", "id": id, "x": 0.0, "y": 0.0, "w": 24.0, "h": 24.0])
        }
        distinctOps.append(["op": "children", "id": 1, "ids": Array(200..<(200 + names.count))])
        p.apply(wireBatch(distinctOps))
        XCTAssertLessThanOrEqual(SymbolRasterCache.shared.count, 4, "cache enforces countLimit via LRU eviction")
        XCTAssertGreaterThan(SymbolRasterCache.shared.bytes, 0)

        // Memory warning clears the cache immediately
        NotificationCenter.default.post(name: UIApplication.didReceiveMemoryWarningNotification, object: nil)
        XCTAssertEqual(SymbolRasterCache.shared.count, 0, "memory warning clears raster cache")
        XCTAssertEqual(SymbolRasterCache.shared.bytes, 0)

        // Presenter reset also clears the cache
        p.apply(wireBatch([
            ["op": "style", "id": 200, "style": ["font_size": 28, "text_color": [0, 122, 255, 255]]],
        ]))
        XCTAssertGreaterThan(SymbolRasterCache.shared.count, 0)
        p.reset()
        XCTAssertEqual(SymbolRasterCache.shared.count, 0, "presenter reset clears raster cache")
    }

    // MARK: - NodePool reuse

    func testNodePoolReusesStaticSymbolLayerWithoutStaleContents() throws {
        let p = makePresenter()
        func collections(_ rows: [(view: Int, root: Int)]) -> [String: Any] {
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 50, "totalExtent": 2000,
                "rows": rows.map { ["view": $0.view, "root": $0.root, "epoch": 1] }, "correction": NSNull()]]]
        }
        func rowOps(_ base: Int, y: Double, symbolName: String?, color: [Double]) -> [[String: Any]] {
            let props: [String: Any] = symbolName.map {
                ["imageSource": "symbol:\($0)", "symbolName": $0, "symbolColorWritten": "1"]
            } ?? [:]
            let style: [String: Any] = symbolName != nil ? ["font_size": 20.0, "text_color": color] : [:]
            return [
                ["op": "create", "id": base, "kind": "view", "props": ["testId": "row-\(base)"], "style": [:]],
                ["op": "create", "id": base + 1, "kind": "image", "props": props, "handlers": [], "style": style],
                ["op": "children", "id": base, "ids": [base + 1]],
                ["op": "frame", "id": base, "x": 0.0, "y": y, "w": 300.0, "h": 44.0],
                ["op": "frame", "id": base + 1, "x": 8.0, "y": 10.0, "w": 24.0, "h": 24.0],
            ]
        }
        p.apply(wireBatch([collections([(10, 10)]),
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]]]
            + rowOps(10, y: 0, symbolName: "star.fill", color: [0, 122, 255, 255])
            + [["op": "children", "id": 1, "ids": [10]], ["op": "roots", "ids": [1]],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
               ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))
        let firstGlyph = try XCTUnwrap(p.views[11])
        let starLayer = try XCTUnwrap(firstGlyph.symbolLayer)
        let starContents = try XCTUnwrap(starLayer.contents as AnyObject?)

        // Retire row 10 and mount row 20 with the same symbol: reuses pooled NodeView and SymbolLayer.
        p.apply(wireBatch([collections([(20, 20)]), ["op": "destroy", "id": 10], ["op": "destroy", "id": 11]]
            + rowOps(20, y: 44, symbolName: "star.fill", color: [0, 122, 255, 255])
            + [["op": "children", "id": 1, "ids": [20]]]))
        let reusedSame = try XCTUnwrap(p.views[21])
        XCTAssertTrue(reusedSame === firstGlyph, "pooled image node reused")
        XCTAssertNil(reusedSame.symbolView)
        XCTAssertTrue(reusedSame.symbolLayer === starLayer, "SymbolLayer preserved across pool reuse")
        XCTAssertTrue((reusedSame.symbolLayer?.contents as AnyObject?) === starContents)

        // Park & reuse for a DIFFERENT symbol: contents update cleanly with zero stale bitmap.
        p.apply(wireBatch([collections([(30, 30)]), ["op": "destroy", "id": 20], ["op": "destroy", "id": 21]]
            + rowOps(30, y: 88, symbolName: "heart.fill", color: [232, 28, 36, 255])
            + [["op": "children", "id": 1, "ids": [30]]]))
        let reusedDiff = try XCTUnwrap(p.views[31])
        XCTAssertTrue(reusedDiff === firstGlyph, "pooled image node reused for new symbol")
        XCTAssertNil(reusedDiff.symbolView)
        XCTAssertNotNil(reusedDiff.symbolLayer?.contents)
        XCTAssertFalse((reusedDiff.symbolLayer?.contents as AnyObject?) === starContents, "stale star bitmap replaced")

        // Park & reuse for a non-symbol image: symbolLayer cleared cleanly.
        p.apply(wireBatch([collections([(40, 40)]), ["op": "destroy", "id": 30], ["op": "destroy", "id": 31]]
            + rowOps(40, y: 132, symbolName: nil, color: [0, 0, 0, 255])
            + [["op": "children", "id": 1, "ids": [40]]]))
        let reusedPlain = try XCTUnwrap(p.views[41])
        XCTAssertTrue(reusedPlain === firstGlyph, "pooled image node reused for non-symbol image")
        XCTAssertNil(reusedPlain.symbolLayer, "non-symbol reuse removes SymbolLayer")
        XCTAssertNil(reusedPlain.symbolView)
    }

    // MARK: - Mount/destroy benchmark & UIView count (100 symbols)

    func testMountDestroyBenchmarkAndViewCountFor100Symbols() throws {
        let p = makePresenter()
        let count = 100
        let names = ["star.fill", "heart.fill", "bolt.fill", "flame.fill", "leaf.fill",
                     "moon.fill", "sun.max.fill", "bell.fill", "bookmark.fill", "paperplane.fill"]

        func buildBatch(effect: String?) -> [[String: Any]] {
            var ops: [[String: Any]] = [
                ["op": "create", "id": 1, "kind": "view", "props": [:], "handlers": [], "style": [:]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 320.0],
            ]
            var ids: [Int] = []
            for i in 0..<count {
                let id = 2 + i
                ids.append(id)
                let name = names[i % names.count]
                var style: [String: Any] = ["font_size": 17, "text_color": [0, 122, 255, 255]]
                if let effect { style["symbol_effect"] = effect }
                ops.append(["op": "create", "id": id, "kind": "image",
                            "props": ["imageSource": "symbol:\(name)", "symbolName": name, "symbolColorWritten": "1"],
                            "handlers": [], "style": style])
                ops.append(["op": "frame", "id": id, "x": Double((i % 10) * 30), "y": Double((i / 10) * 30), "w": 24.0, "h": 24.0])
            }
            ops += [["op": "children", "id": 1, "ids": ids], ["op": "roots", "ids": [1]]]
            return ops
        }

        let staticBatch = wireBatch(buildBatch(effect: nil))
        let effectBatch = wireBatch(buildBatch(effect: "bounce"))

        // Verify UIView counts: 101 vs 201 (0 UIImageViews vs 100 UIImageViews).
        p.apply(staticBatch)
        let staticRoot = try XCTUnwrap(p.views[1])
        let staticViews = countViews(staticRoot)
        let staticImageViews = countImageViews(staticRoot)
        XCTAssertEqual(staticViews, 1 + count, "100 static symbols allocate only 100 NodeViews (0 child UIImageViews)")
        XCTAssertEqual(staticImageViews, 0)
        p.reset()

        p.apply(effectBatch)
        let effectRoot = try XCTUnwrap(p.views[1])
        let effectViews = countViews(effectRoot)
        let effectImageViews = countImageViews(effectRoot)
        XCTAssertEqual(effectViews, 1 + count * 2, "100 effect symbols allocate 100 NodeViews + 100 child UIImageViews")
        XCTAssertEqual(effectImageViews, count)
        p.reset()

        // Measure warm-cache mount+layout+destroy of 100 fresh nodes (unpooled) across 10 rounds.
        let rounds = 10
        do {
            let warm = Presenter()
            warm.viewport.frame = window.bounds
            window.addSubview(warm.viewport)
            warm.apply(staticBatch)
            warm.viewport.removeFromSuperview()
        }
        var staticElapsed = 0.0
        for _ in 0..<rounds {
            let t0 = CFAbsoluteTimeGetCurrent()
            let cur = Presenter()
            cur.viewport.frame = window.bounds
            window.addSubview(cur.viewport)
            cur.apply(staticBatch)
            cur.views[1]?.layoutIfNeeded()
            cur.viewport.removeFromSuperview()
            staticElapsed += CFAbsoluteTimeGetCurrent() - t0
        }
        var effectElapsed = 0.0
        for _ in 0..<rounds {
            let t0 = CFAbsoluteTimeGetCurrent()
            let cur = Presenter()
            cur.viewport.frame = window.bounds
            window.addSubview(cur.viewport)
            cur.apply(effectBatch)
            cur.views[1]?.layoutIfNeeded()
            cur.viewport.removeFromSuperview()
            effectElapsed += CFAbsoluteTimeGetCurrent() - t0
        }
        let staticMs = staticElapsed * 1000 / Double(rounds)
        let effectMs = effectElapsed * 1000 / Double(rounds)
        XCTContext.runActivity(named: String(format: "100 symbols mount+destroy: SymbolLayer=%.2fms (%d UIViews) vs UIImageView=%.2fms (%d UIViews)",
                                             staticMs, staticViews, effectMs, effectViews)) { _ in }
        XCTAssertLessThan(staticViews, effectViews)
    }
}
#endif
