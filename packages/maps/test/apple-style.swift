import ExactPackage
import Foundation
import ImageIO
import MapKit
#if os(macOS)
import AppKit
#else
import UIKit
#endif

@main
private struct AppleStyleTest {
    private enum Want { case std(MKStandardMapConfiguration.EmphasisStyle), imagery(Bool), hybrid(Bool) }
    private static var failures: [String] = []
    private static func check(_ ok: Bool, _ msg: String) { if !ok { failures.append(msg) } }
    private static func base(_ extra: [String: String] = [:]) -> [String: String] { ["latitude": "37.7946", "longitude": "-122.404", "zoomLevel": "15"].merging(extra) { _, v in v } }
    private static func expectCfg(_ cfg: MKMapConfiguration?, _ want: Want, _ label: String) {
        guard let cfg else { return failures.append("\(label): missing configuration") }
        switch want {
        case .std(let e):
            guard let std = cfg as? MKStandardMapConfiguration else { return failures.append("\(label): \(type(of: cfg))") }
            check(std.emphasisStyle == e, "\(label): emphasis \(std.emphasisStyle.rawValue) != \(e.rawValue)")
        case .imagery(let hi): check((cfg as? MKImageryMapConfiguration).map { !hi || $0.elevationStyle == .realistic } ?? false, "\(label): \(type(of: cfg))")
        case .hybrid(let hi): check((cfg as? MKHybridMapConfiguration).map { !hi || $0.elevationStyle == .realistic } ?? false, "\(label): \(type(of: cfg))")
        }
    }
    private static func expectRefusal(_ key: String, _ label: String, _ body: () throws -> Void) {
        do {
            try body()
            failures.append("\(label): expected refusal")
        } catch let e as ExactPackageRefusal {
            check(e.description.contains(key), "\(label): omitted \(key): \(e)")
        } catch { failures.append("\(label): unexpected \(error)") }
    }
    private static func apply(_ view: ExactPackageView, _ extra: [String: String] = [:], _ want: Want, _ label: String) throws {
        try view.setProps(base(extra))
        expectCfg((view.view as! MKMapView).preferredConfiguration, want, label)
    }
    #if os(macOS)
    private static func a11yLabel(_ map: MKMapView) -> String? { map.accessibilityLabel() }
    #else
    private static func a11yLabel(_ map: MKMapView) -> String? { map.accessibilityLabel }
    #endif

    static func main() throws {
        defer { MapsModule.hatch = nil }
        let module = MapsModule(context: ExactPackageContext(agent: true, session: "style", changed: { _ in }, log: { _ in }, now: { 0 }))
        let noop = ExactPackageEvents(send: { _, _ in }, size: { _ in })
        let cases: [(String, [String: String], Want)] = [
            ("standard", ["apple.mapType": "standard"], .std(.default)),
            ("mutedStandard", ["apple.mapType": "mutedStandard"], .std(.muted)),
            ("satellite", ["apple.mapType": "satellite"], .imagery(false)),
            ("hybrid", ["apple.mapType": "hybrid"], .hybrid(false)),
            ("emphasis muted", ["apple.emphasisStyle": "muted"], .std(.muted)),
            ("emphasis default", ["apple.emphasisStyle": "default"], .std(.default)),
            ("standard+muted", ["apple.mapType": "standard", "apple.emphasisStyle": "muted"], .std(.muted)),
            ("mutedStandard+default", ["apple.mapType": "mutedStandard", "apple.emphasisStyle": "default"], .std(.default)),
            ("satellite+muted", ["apple.mapType": "satellite", "apple.emphasisStyle": "muted"], .imagery(false)),
            ("hybrid+muted", ["apple.mapType": "hybrid", "apple.emphasisStyle": "muted"], .hybrid(false)),
        ]
        var seen: [MKMapConfiguration] = []
        MapsModule.hatch = { seen.append($0.preferredConfiguration) }
        for (label, extra, want) in cases {
            seen.removeAll()
            let view = try module.view("exact-map", id: label, props: base(extra), events: noop)
            expectCfg((view.view as! MKMapView).preferredConfiguration, want, label)
            expectCfg(seen.first, want, "\(label) first hatch")
            try apply(view, [:], .std(.default), "\(label) clear")
            view.destroy()
        }
        let bad = [("apple.mapType", "roadmap"), ("apple.mapType", ""), ("apple.emphasisStyle", "bold"), ("apple.emphasisStyle", "")]
        var hatchCalls = 0
        MapsModule.hatch = { map in
            hatchCalls += 1
            if hatchCalls == 1 { map.preferredConfiguration = MKHybridMapConfiguration(elevationStyle: .realistic) }
        }
        let view = try module.view("exact-map", id: "u", props: base(["aria-label": "Before"]), events: noop)
        let map = view.view as! MKMapView
        expectCfg(map.preferredConfiguration, .hybrid(true), "hatch lost on mount")
        let retained = map.preferredConfiguration
        try apply(view, ["aria-label": "Unstyled", "zoomLevel": "14"], .hybrid(true), "hatch lost on update")
        for (label, extra, want) in cases {
            try apply(view, extra, want, label)
        }
        (retained as? MKHybridMapConfiguration)?.elevationStyle = .flat
        let hatchBeforeBad = hatchCalls
        for (k, v) in bad {
            expectRefusal(k, "setProps \(k)=\(v)") { try view.setProps(base([k: v, "aria-label": "Bad"])) }
            expectCfg(map.preferredConfiguration, .hybrid(false), "after \(k)=\(v)")
            check(hatchCalls == hatchBeforeBad && a11yLabel(map) != "Bad", "mutated on refused \(k)=\(v)")
        }
        for (kind, want) in [("satellite", Want.imagery(false)), ("hybrid", Want.hybrid(false))] {
            try apply(view, ["apple.mapType": kind, "apple.emphasisStyle": "default"], want, "\(kind) default class")
            let active = map.preferredConfiguration
            try view.setProps(base(["apple.mapType": kind, "apple.emphasisStyle": "muted"]))
            check(map.preferredConfiguration === active, "\(kind) emphasis-only change replaced configuration")
            expectRefusal("apple.emphasisStyle", "\(kind) invalid emphasis") { try view.setProps(base(["apple.mapType": kind, "apple.emphasisStyle": "bold"])) }
            check(map.preferredConfiguration === active, "\(kind) refused emphasis replaced configuration")
        }
        try apply(view, [:], .hybrid(true), "clear lost hatch config")
        map.preferredConfiguration = MKImageryMapConfiguration(elevationStyle: .realistic)
        try apply(view, ["apple.emphasisStyle": "muted"], .std(.muted), "re-style")
        try apply(view, [:], .imagery(true), "second clear")
        view.destroy()
        var touched = false
        MapsModule.hatch = { _ in touched = true }
        let loadWatch = ExactPackageEvents(send: { id, _ in if id == 7 { touched = true } }, size: { _ in })
        for (k, v) in bad {
            touched = false
            expectRefusal(k, "view \(k)=\(v)") { _ = try module.view("exact-map", id: "bad", props: base([k: v]), events: loadWatch) }
            check(!touched, "view created before refusing \(k)=\(v)")
        }
        check(module.liveMapCount == 0, "expected 0 live maps after style views destroyed, got \(module.liveMapCount)")
        // MapView.destroy() removes its entry from MapsModule.maps and releases the view without waiting for module.destroy().
        weak var releasedView: AnyObject?
        try autoreleasepool {
            let ephemeral = try module.view("exact-map", id: "ephemeral", props: base(), events: noop)
            releasedView = ephemeral
            check(module.liveMapCount == 1, "expected 1 live map after mount, got \(module.liveMapCount)")
            ephemeral.destroy()
            check(module.liveMapCount == 0, "MapView.destroy() did not remove entry from MapsModule.maps")
            ephemeral.destroy()
            check(module.liveMapCount == 0, "second destroy() mutated liveMapCount")
        }
        check(releasedView == nil, "destroyed MapView remained retained after destroy()")
        // Destroying a superseded view with a reused ID must not evict the live replacement.
        let firstSameId = try module.view("exact-map", id: "reused", props: base(), events: noop)
        let secondSameId = try module.view("exact-map", id: "reused", props: base(), events: noop)
        check(module.liveMapCount == 1, "expected 1 live map for reused id, got \(module.liveMapCount)")
        firstSameId.destroy()
        check(module.liveMapCount == 1, "destroying superseded view evicted active replacement")
        secondSameId.destroy()
        check(module.liveMapCount == 0, "destroying active replacement left live map behind")
        module.destroy {}
        #if os(iOS)
        try testCameraRoundTrip()
        #endif
        try testMarkerImages()
        try testUnboundSelectionPersistsAcrossUpdates()
        if !failures.isEmpty {
            fputs(failures.map { "FAIL: \($0)\n" }.joined(), stderr)
            exit(1)
        }
        print("apple-style ok")
    }

    private static func writePng(to url: URL, width: Int, height: Int, r: CGFloat, g: CGFloat, b: CGFloat) throws {
        let space = CGColorSpaceCreateDeviceRGB()
        let ctx = CGContext(
            data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        )!
        ctx.setFillColor(CGColor(srgbRed: r, green: g, blue: b, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let img = ctx.makeImage()!
        let dest = CGImageDestinationCreateWithURL(url as CFURL, "public.png" as CFString, 1, nil)!
        CGImageDestinationAddImage(dest, img, nil)
        check(CGImageDestinationFinalize(dest), "finalize png \(url.lastPathComponent)")
    }

    private static func json(_ value: Any) throws -> String {
        let data = try JSONSerialization.data(withJSONObject: value)
        return String(data: data, encoding: .utf8)!
    }

    private static func near(_ a: CGFloat, _ b: CGFloat, _ tol: CGFloat = 0.01) -> Bool {
        abs(a - b) <= tol
    }

    #if os(macOS)
    private static func a11y(_ v: MKAnnotationView) -> String? { v.accessibilityLabel() }
    #else
    private static func a11y(_ v: MKAnnotationView) -> String? { v.accessibilityLabel }
    #endif

    #if os(iOS)
    /// An app that keeps the camera in its state writes each `moveend` back to `zoomLevel`. Where the layout margins
    /// leave the map less than its bounds (the safe area on iOS), that must not change the zoom. A map with no window gets no `moveend` on macOS, so this runs on iOS only.
    private static func testCameraRoundTrip() throws {
        var reported: [String: Any]?
        let events = ExactPackageEvents(send: { kind, text in
            guard kind == 8, let body = try? JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any],
                  body["exact:event"] as? String == "moveend", let camera = (body["args"] as? [[String: Any]])?.first else { return }
            reported = camera
        }, size: { _ in })
        let module = MapsModule(context: ExactPackageContext(agent: true, session: "camera", changed: { _ in }, log: { _ in }, now: { 0 }))
        let view = try module.view("exact-map", id: "camera", props: base(), events: events)
        let map = view.view as! MKMapView
        map.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        #if os(iOS) || os(tvOS)
        map.layoutMargins = UIEdgeInsets(top: 60, left: 0, bottom: 300, right: 0)
        map.layoutIfNeeded()
        #endif
        func spin() { RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.3)) }
        try view.setProps(base(["zoomLevel": "15"]))
        spin()
        check((reported?["zoom"] as? Double).map { near(CGFloat($0), 15, 0.01) } ?? false, "camera: zoomLevel 15 reported \(String(describing: reported?["zoom"]))")
        for round in 1...5 {
            guard let zoom = reported?["zoom"] as? Double else { failures.append("camera: no moveend"); break }
            try view.setProps(base(["zoomLevel": "\(zoom)"]))
            spin()
            check((reported?["zoom"] as? Double).map { near(CGFloat($0), 15, 0.01) } ?? false,
                  "camera: writing the reported zoom back, round \(round), moved it to \(String(describing: reported?["zoom"]))")
        }
        view.destroy()
        module.destroy {}
    }
    #endif

    private static func testMarkerImages() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("exact-maps-img-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let pinUrl = dir.appendingPathComponent("pin.png")
        let areaUrl = dir.appendingPathComponent("area.png")
        let areaSelUrl = dir.appendingPathComponent("area-selected.png")
        let wideUrl = dir.appendingPathComponent("wide.png")
        let tallRotUrl = dir.appendingPathComponent("tall-rot6.jpg")
        let maxOkUrl = dir.appendingPathComponent("max-16384x2.png")
        let maxOverUrl = dir.appendingPathComponent("over-16385x2.png")
        let maxOverTallUrl = dir.appendingPathComponent("over-2x16385.png")
        let corruptUrl = dir.appendingPathComponent("corrupt.png")
        try writePng(to: pinUrl, width: 64, height: 80, r: 0.9, g: 0.1, b: 0.1)
        try writePng(to: areaUrl, width: 96, height: 96, r: 0.1, g: 0.3, b: 0.9)
        try writePng(to: areaSelUrl, width: 96, height: 96, r: 0.1, g: 0.8, b: 0.2)
        try writePng(to: wideUrl, width: 1024, height: 512, r: 0.2, g: 0.6, b: 0.8)
        try writePng(to: maxOkUrl, width: 16_384, height: 2, r: 0.2, g: 0.7, b: 0.3)
        try writePng(to: maxOverUrl, width: 16_385, height: 2, r: 0.8, g: 0.2, b: 0.2)
        try writePng(to: maxOverTallUrl, width: 2, height: 16_385, r: 0.8, g: 0.2, b: 0.2)
        // Stored 512x1024 with EXIF orientation 6 (90 deg CW -> oriented 1024x512): quadrants (R,G / Y,B) -> upright (Y,R / B,G).
        do {
            let w = 512, h = 1024
            let space = CGColorSpaceCreateDeviceRGB()
            let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            // CGContext origin is bottom-left: y=[h/2, h) is image top, y=[0, h/2) is image bottom.
            ctx.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)); ctx.fill(CGRect(x: 0, y: h / 2, width: w / 2, height: h / 2))
            ctx.setFillColor(CGColor(srgbRed: 0, green: 1, blue: 0, alpha: 1)); ctx.fill(CGRect(x: w / 2, y: h / 2, width: w / 2, height: h / 2))
            ctx.setFillColor(CGColor(srgbRed: 1, green: 1, blue: 0, alpha: 1)); ctx.fill(CGRect(x: 0, y: 0, width: w / 2, height: h / 2))
            ctx.setFillColor(CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1)); ctx.fill(CGRect(x: w / 2, y: 0, width: w / 2, height: h / 2))
            let img = ctx.makeImage()!
            let dest = CGImageDestinationCreateWithURL(tallRotUrl as CFURL, "public.jpeg" as CFString, 1, nil)!
            let props: [CFString: Any] = [kCGImagePropertyOrientation: 6, kCGImageDestinationLossyCompressionQuality: 1.0]
            CGImageDestinationAddImage(dest, img, props as CFDictionary)
            check(CGImageDestinationFinalize(dest), "finalize tall-rot6.jpg")
        }
        try Data("not-a-png".utf8).write(to: corruptUrl)

        let assets: [String: URL] = [
            "assets/pin.png": pinUrl,
            "pin.png": pinUrl,
            "assets/area.png": areaUrl,
            "assets/area-selected.png": areaSelUrl,
            "assets/wide.png": wideUrl,
            "assets/tall-rot6.jpg": tallRotUrl,
            "assets/max-16384x2.png": maxOkUrl,
            "assets/over-16385x2.png": maxOverUrl,
            "assets/over-2x16385.png": maxOverTallUrl,
            "assets/corrupt.png": corruptUrl,
        ]
        var assetLookups: [String] = []
        var logs: [String] = []
        let ctx = ExactPackageContext(
            agent: true,
            session: "img",
            changed: { _ in },
            log: { logs.append($0) },
            now: { 0 },
            asset: { path in
                assetLookups.append(path)
                return assets[path]
            }
        )
        let module = MapsModule(context: ctx)
        let noop = ExactPackageEvents(send: { _, _ in }, size: { _ in })

        let markers: [[String: Any]] = [
            [
                "id": "pin", "latitude": 37.7955, "longitude": -122.3937, "title": "Cafe", "zIndex": 10,
                "image": ["src": "assets/pin.png", "width": 32, "height": 40],
            ],
            [
                "id": "area", "latitude": 37.8024, "longitude": -122.4058, "title": "North Beach", "zIndex": 20,
                "badge": ["label": "$24"],
                "image": [
                    "src": "assets/area.png", "width": 96, "height": 96,
                    "anchor": ["x": 0.5, "y": 0.5], "selected": "assets/area-selected.png",
                ],
            ],
            [
                "id": "corner", "latitude": 37.79, "longitude": -122.40, "title": "Corner",
                "image": ["src": "assets/pin.png", "width": 40, "height": 20, "anchor": ["x": 0.0, "y": 0.0]],
            ],
            [
                "id": "missing-sel", "latitude": 37.791, "longitude": -122.401, "title": "No Sel",
                "image": ["src": "assets/pin.png", "width": 32, "height": 40, "selected": "assets/missing.png"],
            ],
            [
                "id": "corrupt-sel", "latitude": 37.7915, "longitude": -122.4015, "title": "Corrupt Sel",
                "image": ["src": "assets/pin.png", "width": 32, "height": 40, "selected": "assets/corrupt.png"],
            ],
            [
                "id": "missing-src", "latitude": 37.792, "longitude": -122.402, "title": "Missing",
                "badge": ["label": "$99"],
                "image": ["src": "assets/nope.png", "width": 32, "height": 40],
            ],
            [
                "id": "bad-scheme", "latitude": 37.793, "longitude": -122.403, "title": "Scheme",
                "image": ["src": "https://cdn.example.com/pin.png?X-Amz-Signature=secret-token-src", "width": 32, "height": 40],
            ],
            [
                "id": "bad-sel-scheme", "latitude": 37.7935, "longitude": -122.4035, "title": "Sel Scheme",
                "image": [
                    "src": "assets/pin.png", "width": 32, "height": 40,
                    "selected": "https://cdn.example.com/sel.png?X-Amz-Signature=secret-token-sel",
                ],
            ],
            [
                "id": "corrupt-with-sel", "latitude": 37.7945, "longitude": -122.4045, "title": "Corrupt Base",
                "image": ["src": "assets/corrupt.png", "width": 96, "height": 96, "selected": "assets/area-selected.png"],
            ],
            [
                "id": "corrupt", "latitude": 37.794, "longitude": -122.404, "title": "Corrupt",
                "image": ["src": "assets/corrupt.png", "width": 32, "height": 40],
            ],
            [
                "id": "bad-dim-zero", "latitude": 37.795, "longitude": -122.405,
                "image": ["src": "assets/pin.png", "width": 0, "height": 40],
            ],
            [
                "id": "bad-dim-big", "latitude": 37.796, "longitude": -122.406,
                "image": ["src": "assets/pin.png", "width": 32, "height": 129],
            ],
            [
                "id": "bad-dim-bool", "latitude": 37.797, "longitude": -122.407,
                "image": ["src": "assets/pin.png", "width": true, "height": 40],
            ],
            [
                "id": "bad-anchor", "latitude": 37.798, "longitude": -122.408,
                "image": ["src": "assets/pin.png", "width": 32, "height": 40, "anchor": ["x": 1.5, "y": -0.2]],
            ],
        ]

        let view = try module.view("exact-map", id: "img", props: base(["markers": try json(markers), "selected": "corrupt-with-sel"]), events: noop)
        let mapView = view as! MapView
        let mkMap = view.view as! PartedMap
        let byId = Dictionary(uniqueKeysWithValues: mkMap.annotations.compactMap { $0 as? Marker }.map { ($0.id, $0) })

        // Declared part IDs include image markers.
        let partIds = mkMap.exactPartIds()
        check(partIds.contains("pin") && partIds.contains("area"), "partIds missing image markers: \(partIds)")

        // 1. Default pin anchor (0.5, 1.0) and 1.06x selected scaling about bottom-center tip.
        let pinMarker = byId["pin"]!
        let pinView = mapView.mapView(mkMap, viewFor: pinMarker) as? ImageAnnotationView
        check(pinView != nil, "pin marker did not produce ImageAnnotationView")
        if let pv = pinView {
            check(near(pv.bounds.width, 32) && near(pv.bounds.height, 40), "pin bounds \(pv.bounds)")
            check(near(pv.centerOffset.x, 0) && near(pv.centerOffset.y, -20), "pin centerOffset \(pv.centerOffset)")
            check(pv.zPriority == mapZPriority(10) && pv.selectedZPriority == .max, "pin zPriority \(pv.zPriority)")
            check(a11y(pv) == "Cafe", "pin a11y \(String(describing: a11y(pv)))")
            let restImg = pv.renderedCGImage
            check(restImg != nil, "pin renderedCGImage nil")
            check(near(pv.renderedImageFrame.origin.x, 0) && near(pv.renderedImageFrame.origin.y, 0) && near(pv.renderedImageFrame.width, 32) && near(pv.renderedImageFrame.height, 40), "pin rest frame \(pv.renderedImageFrame)")
            pv.setSelected(true, animated: false)
            check(pv.renderedCGImage === restImg, "pin selected changed image unexpectedly")
            check(near(pv.bounds.width, 32) && near(pv.bounds.height, 40), "pin bounds shifted on select \(pv.bounds)")
            check(near(pv.centerOffset.x, 0) && near(pv.centerOffset.y, -20), "pin centerOffset shifted on select")
            let sf = pv.renderedImageFrame
            check(near(sf.width, 32 * 1.06) && near(sf.height, 40 * 1.06), "pin selected size \(sf)")
            check(near(sf.midX, 16) && near(sf.maxY, 40), "pin tip drifted on select: \(sf)")
        }

        // 1b. Selected 128x128 bottom-anchored marker extends 7.68 pt above its bounds and 3.84 pt on each side;
        // pointer hit-testing and PartedMap part lookup must cover the enlarged visible edges while keeping the tip fixed.
        let bigSpec = MarkerSpec(
            id: "big", latitude: 37.7955, longitude: -122.3937, title: "Big", badge: nil,
            image: ResolvedMarkerImage(
                spec: MarkerImageSpec(src: "assets/pin.png", width: 128, height: 128, anchor: .defaultPin, selected: nil),
                baseKey: pinMarker.image!.baseKey,
                base: pinMarker.image!.base
            ),
            imageAuthored: true, zIndex: 10
        )
        let bigMarker = Marker(spec: bigSpec)
        if let bv = mapView.mapView(mkMap, viewFor: bigMarker) as? ImageAnnotationView {
            bv.setSelected(true, animated: false)
            let sf = bv.renderedImageFrame
            check(near(sf.width, 128 * 1.06) && near(sf.height, 128 * 1.06), "big selected size \(sf)")
            check(near(sf.midX, 64) && near(sf.maxY, 128), "big tip drifted on select: \(sf)")
            // 4 pt inside the enlarged top edge (y = -4), and 2 pt inside the enlarged left/right edges.
            let topEdge = CGPoint(x: 64, y: -4)
            let leftEdge = CGPoint(x: -2, y: 64)
            let rightEdge = CGPoint(x: 130, y: 64)
            let outsideTop = CGPoint(x: 64, y: -10)
            let outsideBottom = CGPoint(x: 64, y: 130)
            #if os(macOS)
            let container = NSView(frame: CGRect(x: 0, y: 0, width: 300, height: 300))
            bv.frame = CGRect(x: 50, y: 50, width: 128, height: 128)
            container.addSubview(bv)
            check(bv.hitTest(bv.convert(topEdge, to: container)) === bv, "macOS hitTest missed enlarged top edge")
            check(bv.hitTest(bv.convert(leftEdge, to: container)) === bv, "macOS hitTest missed enlarged left edge")
            check(bv.hitTest(bv.convert(rightEdge, to: container)) === bv, "macOS hitTest missed enlarged right edge")
            check(bv.hitTest(bv.convert(outsideTop, to: container)) == nil, "macOS hitTest accepted outside top edge")
            check(bv.hitTest(bv.convert(outsideBottom, to: container)) == nil, "macOS hitTest accepted outside bottom edge")
            #else
            check(bv.point(inside: topEdge, with: nil), "UIKit point(inside:) missed enlarged top edge")
            check(bv.point(inside: leftEdge, with: nil), "UIKit point(inside:) missed enlarged left edge")
            check(bv.point(inside: rightEdge, with: nil), "UIKit point(inside:) missed enlarged right edge")
            check(!bv.point(inside: outsideTop, with: nil), "UIKit point(inside:) accepted outside top edge")
            check(!bv.point(inside: outsideBottom, with: nil), "UIKit point(inside:) accepted outside bottom edge")
            #endif
            // Part lookup hit-testing covers the same scaled image frame in window coordinates.
            check(PartedMap.annotationView(bv, containsWindowPoint: bv.convert(topEdge, to: nil)), "PartedMap lookup missed enlarged top edge")
            check(PartedMap.annotationView(bv, containsWindowPoint: bv.convert(leftEdge, to: nil)), "PartedMap lookup missed enlarged left edge")
            check(PartedMap.annotationView(bv, containsWindowPoint: bv.convert(rightEdge, to: nil)), "PartedMap lookup missed enlarged right edge")
            check(!PartedMap.annotationView(bv, containsWindowPoint: bv.convert(outsideTop, to: nil)), "PartedMap lookup accepted outside top edge")
            check(!PartedMap.annotationView(bv, containsWindowPoint: bv.convert(outsideBottom, to: nil)), "PartedMap lookup accepted outside bottom edge")
            // Deselecting returns hitBounds to the unscaled frame.
            bv.setSelected(false, animated: false)
            check(!PartedMap.annotationView(bv, containsWindowPoint: bv.convert(topEdge, to: nil)), "unselected PartedMap lookup still included enlarged top edge")
            #if !os(macOS)
            check(!bv.point(inside: topEdge, with: nil), "unselected UIKit point(inside:) still included enlarged top edge")
            #endif
        } else {
            failures.append("big marker did not produce ImageAnnotationView")
        }

        // 2. Area marker: image wins over badge (including a11y), center anchor (0.5, 0.5), selected swaps picture without 1.06x.
        let areaMarker = byId["area"]!
        let areaView = mapView.mapView(mkMap, viewFor: areaMarker) as? ImageAnnotationView
        check(areaView != nil, "area marker with badge did not produce ImageAnnotationView")
        if let av = areaView {
            check(a11y(av) == "North Beach", "area a11y should omit badge label: \(String(describing: a11y(av)))")
            check(near(av.bounds.width, 96) && near(av.bounds.height, 96), "area bounds \(av.bounds)")
            check(near(av.centerOffset.x, 0) && near(av.centerOffset.y, 0), "area centerOffset \(av.centerOffset)")
            let restCg = av.renderedCGImage
            av.setSelected(true, animated: false)
            check(av.renderedCGImage !== restCg && av.renderedCGImage != nil, "area selected did not swap image")
            check(near(av.renderedImageFrame.width, 96) && near(av.renderedImageFrame.height, 96) && near(av.renderedImageFrame.origin.x, 0) && near(av.renderedImageFrame.origin.y, 0), "area selected frame should not scale: \(av.renderedImageFrame)")
        }

        // 3. Top-left anchor (0, 0) offsets (+W/2, +H/2) and keeps (0, 0) fixed on 1.06x select.
        if let cv = mapView.mapView(mkMap, viewFor: byId["corner"]!) as? ImageAnnotationView {
            check(near(cv.centerOffset.x, 20) && near(cv.centerOffset.y, 10), "corner centerOffset \(cv.centerOffset)")
            cv.setSelected(true, animated: false)
            check(near(cv.renderedImageFrame.minX, 0) && near(cv.renderedImageFrame.minY, 0), "corner top-left drifted: \(cv.renderedImageFrame)")
            check(near(cv.renderedImageFrame.width, 40 * 1.06) && near(cv.renderedImageFrame.height, 20 * 1.06), "corner scaled size \(cv.renderedImageFrame)")
        } else {
            failures.append("corner marker did not produce ImageAnnotationView")
        }

        // 4. Missing or corrupt selected image falls back to src scaled 1.06x when selected.
        for selId in ["missing-sel", "corrupt-sel"] {
            if let mv = mapView.mapView(mkMap, viewFor: byId[selId]!) as? ImageAnnotationView {
                let rest = mv.renderedCGImage
                mv.setSelected(true, animated: false)
                check(mv.renderedCGImage === rest && near(mv.renderedImageFrame.width, 32 * 1.06), "\(selId) should scale src 1.06x")
            } else {
                failures.append("\(selId) did not produce ImageAnnotationView")
            }
        }

        // 5. Out-of-range anchor warns and defaults to bottom-center (0.5, 1.0).
        if let bv = mapView.mapView(mkMap, viewFor: byId["bad-anchor"]!) as? ImageAnnotationView {
            check(near(bv.centerOffset.x, 0) && near(bv.centerOffset.y, -20), "bad-anchor default centerOffset \(bv.centerOffset)")
        } else {
            failures.append("bad-anchor did not produce ImageAnnotationView")
        }

        // 6. Missing, scheme-rejected, corrupt (even when mounted selected with valid selected asset), and invalid-dimension images fall back to MKMarkerAnnotationView.
        for fallbackId in ["missing-src", "bad-scheme", "corrupt", "corrupt-with-sel", "bad-dim-zero", "bad-dim-big", "bad-dim-bool"] {
            let v = mapView.mapView(mkMap, viewFor: byId[fallbackId]!)
            check(v is MKMarkerAnnotationView, "\(fallbackId) should fall back to MKMarkerAnnotationView, got \(String(describing: v))")
        }
        if let fv = mapView.mapView(mkMap, viewFor: byId["missing-src"]!) {
            check(a11y(fv) == "Missing", "missing-src with badge should keep title a11y: \(String(describing: a11y(fv)))")
        }
        // Diagnostics name the failing field without leaking raw asset paths or signed URLs.
        check(logs.contains { $0.contains("image.src") }, "expected image.src diagnostic in logs: \(logs)")
        check(logs.contains { $0.contains("image.selected") }, "expected image.selected diagnostic in logs: \(logs)")
        for line in logs {
            for secret in ["secret-token-src", "secret-token-sel", "cdn.example.com", "assets/nope.png", "assets/corrupt.png", "assets/missing.png"] {
                check(!line.contains(secret), "diagnostic leaked \(secret): \(line)")
            }
        }

        // 7. 100 markers sharing one image decode once and share the same CGImage; cache stays bounded <= 64.
        let decodesBefore = mapView.imageCache.decodeCount
        let hundred: [[String: Any]] = (0..<100).map { i in
            ["id": "p\(i)", "latitude": 37.79, "longitude": -122.40, "image": ["src": "assets/pin.png", "width": 32, "height": 40]]
        }
        let lookupsBefore = assetLookups.count
        try view.setProps(base(["markers": try json(hundred)]))
        check(mapView.imageCache.decodeCount == decodesBefore, "100 markers re-decoded cached pin.png: \(mapView.imageCache.decodeCount) vs \(decodesBefore)")
        check(assetLookups.count == lookupsBefore + 1, "expected 1 asset lookup across 100 markers, got \(assetLookups.count - lookupsBefore)")
        let m0 = mkMap.annotations.compactMap { $0 as? Marker }.first { $0.id == "p0" }!
        let m99 = mkMap.annotations.compactMap { $0 as? Marker }.first { $0.id == "p99" }!
        check(m0.image?.base === m99.image?.base, "markers sharing src should share CGImage")

        // Bound check: decoding 80 distinct pixel sizes caps cache at 64.
        let cache = MarkerImageCache(maxEntries: 64)
        for s in 1...80 {
            check(cache.decode(url: pinUrl, targetWidth: s, targetHeight: s) != nil, "cache decode \(s) failed")
        }
        check(cache.count == 64, "cache exceeded bound: \(cache.count)")

        // 7a. Appending a 66th marker past the 64-entry cache reuses live annotations' decoded CGImages
        // instead of thrashing the LRU and re-decoding all 66 markers on the main thread.
        let sixtyFive: [[String: Any]] = (1...65).map { w in
            ["id": "w\(w)", "latitude": 37.79, "longitude": -122.40, "image": ["src": "assets/pin.png", "width": w, "height": 40]]
        }
        try view.setProps(base(["markers": try json(sixtyFive)]))
        let liveBefore = Dictionary(
            uniqueKeysWithValues: mkMap.annotations.compactMap { $0 as? Marker }.map { ($0.id, $0.image?.base) }
        )
        let decodesBeforeAppend = mapView.imageCache.decodeCount
        var sixtySix = sixtyFive
        sixtySix.append(["id": "w66", "latitude": 37.79, "longitude": -122.40, "image": ["src": "assets/pin.png", "width": 66, "height": 40]])
        try view.setProps(base(["markers": try json(sixtySix)]))
        let appendDecodes = mapView.imageCache.decodeCount - decodesBeforeAppend
        check(appendDecodes == 1, "appending 66th marker decoded \(appendDecodes) times, expected 1")
        for w in 1...65 {
            let cur = mkMap.annotations.compactMap { $0 as? Marker }.first { $0.id == "w\(w)" }
            check(cur?.image?.base === liveBefore["w\(w)"]!, "w\(w) did not reuse live CGImage on append")
        }
        // Moving an existing marker past the cache size (w1) reuses its image without decoding.
        let decodesBeforeMove = mapView.imageCache.decodeCount
        sixtySix[0] = ["id": "w1", "latitude": 37.80, "longitude": -122.41, "image": ["src": "assets/pin.png", "width": 1, "height": 40, "anchor": ["x": 0.5, "y": 0.5]]]
        try view.setProps(base(["markers": try json(sixtySix)]))
        check(mapView.imageCache.decodeCount == decodesBeforeMove, "updating w1 position/anchor decoded \(mapView.imageCache.decodeCount - decodesBeforeMove) times, expected 0")

        // 7a2. Source-size boundary: 16,384x2 is accepted; 16,385x2 and 2x16,385 fall back to default pin (and 16,385x2 selected falls back to 1.06x).
        try view.setProps(base(["markers": try json([
            ["id": "bound-ok", "latitude": 37.79, "longitude": -122.40, "title": "Bound OK", "image": ["src": "assets/max-16384x2.png", "width": 32, "height": 40]],
            ["id": "bound-over-w", "latitude": 37.791, "longitude": -122.401, "title": "Over W", "image": ["src": "assets/over-16385x2.png", "width": 32, "height": 40]],
            ["id": "bound-over-h", "latitude": 37.792, "longitude": -122.402, "title": "Over H", "image": ["src": "assets/over-2x16385.png", "width": 32, "height": 40]],
            ["id": "bound-over-sel", "latitude": 37.793, "longitude": -122.403, "title": "Over Sel", "image": ["src": "assets/pin.png", "width": 32, "height": 40, "selected": "assets/over-16385x2.png"]],
        ])]))
        let boundById = Dictionary(uniqueKeysWithValues: mkMap.annotations.compactMap { $0 as? Marker }.map { ($0.id, $0) })
        check(mapView.mapView(mkMap, viewFor: boundById["bound-ok"]!) is ImageAnnotationView, "16384x2 should render ImageAnnotationView")
        check(mapView.mapView(mkMap, viewFor: boundById["bound-over-w"]!) is MKMarkerAnnotationView, "16385x2 should fall back to MKMarkerAnnotationView")
        check(mapView.mapView(mkMap, viewFor: boundById["bound-over-h"]!) is MKMarkerAnnotationView, "2x16385 should fall back to MKMarkerAnnotationView")
        if let overselView = mapView.mapView(mkMap, viewFor: boundById["bound-over-sel"]!) as? ImageAnnotationView {
            let rest = overselView.renderedCGImage
            overselView.setSelected(true, animated: false)
            check(overselView.renderedCGImage === rest && near(overselView.renderedImageFrame.width, 32 * 1.06), "oversized selected should scale src 1.06x")
        } else {
            failures.append("bound-over-sel did not produce ImageAnnotationView")
        }

        // 7b. Mismatched aspect ratios (1024x512 and EXIF-6 512x1024 -> oriented 1024x512) displayed at 64x64
        // must keep full target resolution on both axes (>= 128x128 at 2x) and apply EXIF orientation upright.
        try view.setProps(base(["markers": try json([
            ["id": "wide", "latitude": 37.79, "longitude": -122.40, "image": ["src": "assets/wide.png", "width": 64, "height": 64]],
            ["id": "rot", "latitude": 37.791, "longitude": -122.401, "image": ["src": "assets/tall-rot6.jpg", "width": 64, "height": 64]],
        ])]))
        let wideM = mkMap.annotations.compactMap { $0 as? Marker }.first { $0.id == "wide" }!
        let rotM = mkMap.annotations.compactMap { $0 as? Marker }.first { $0.id == "rot" }!
        if let wideCg = wideM.image?.base {
            check(wideCg.width >= 128 && wideCg.height >= 128 && wideCg.width == wideCg.height, "wide 1024x512 at 64x64 expected square target >=128, got \(wideCg.width)x\(wideCg.height)")
        } else {
            failures.append("wide marker image missing")
        }
        if let rotCg = rotM.image?.base {
            check(rotCg.width >= 128 && rotCg.height >= 128 && rotCg.width == rotCg.height, "rot6 512x1024 at 64x64 expected square target >=128, got \(rotCg.width)x\(rotCg.height)")
            // Render rotCg into an RGBA buffer and verify upright EXIF-6 quadrants (top-left Y, top-right R, bottom-left B, bottom-right G).
            let rw = rotCg.width, rh = rotCg.height
            var rgba = [UInt8](repeating: 0, count: rw * rh * 4)
            let cs = CGColorSpaceCreateDeviceRGB()
            if let ctx = CGContext(data: &rgba, width: rw, height: rh, bitsPerComponent: 8, bytesPerRow: rw * 4,
                                   space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) {
                ctx.draw(rotCg, in: CGRect(x: 0, y: 0, width: rw, height: rh))
                // Top row in CGImage corresponds to row 0 in memory (top-down bitmap buffer).
                func px(_ x: Int, _ y: Int) -> (Int, Int, Int) {
                    let i = (y * rw + x) * 4
                    return (Int(rgba[i]), Int(rgba[i + 1]), Int(rgba[i + 2]))
                }
                func close(_ got: (Int, Int, Int), _ r: Int, _ g: Int, _ b: Int, _ name: String) {
                    check(abs(got.0 - r) <= 20 && abs(got.1 - g) <= 20 && abs(got.2 - b) <= 20, "rot6 \(name) got \(got), want (\(r),\(g),\(b))")
                }
                close(px(rw / 4, rh / 4), 255, 255, 0, "top-left yellow")
                close(px(3 * rw / 4, rh / 4), 255, 0, 0, "top-right red")
                close(px(rw / 4, 3 * rh / 4), 0, 0, 255, "bottom-left blue")
                close(px(3 * rw / 4, 3 * rh / 4), 0, 255, 0, "bottom-right green")
            }
        } else {
            failures.append("rot6 marker image missing")
        }

        // 8. Kind transitions: image -> badge -> pin -> image replaces annotation; image -> image updates in place.
        try view.setProps(base(["markers": try json([["id": "swap", "latitude": 37.79, "longitude": -122.40, "image": ["src": "assets/pin.png", "width": 32, "height": 40]]])]))
        let firstAnn = mkMap.annotations.compactMap { $0 as? Marker }.first { $0.id == "swap" }!
        check(firstAnn.kind == .image, "swap initial kind")
        try view.setProps(base(["markers": try json([["id": "swap", "latitude": 37.79, "longitude": -122.40, "image": ["src": "assets/area.png", "width": 48, "height": 48]]])]))
        let sameAnn = mkMap.annotations.compactMap { $0 as? Marker }.first { $0.id == "swap" }!
        check(sameAnn === firstAnn && sameAnn.image?.spec.width == 48, "image->image should update in place")
        try view.setProps(base(["markers": try json([["id": "swap", "latitude": 37.79, "longitude": -122.40, "badge": ["label": "$12"]]])]))
        let badgeAnn = mkMap.annotations.compactMap { $0 as? Marker }.first { $0.id == "swap" }!
        check(badgeAnn !== firstAnn && badgeAnn.kind == .badge, "image->badge should replace annotation")
        try view.setProps(base(["markers": try json([["id": "swap", "latitude": 37.79, "longitude": -122.40]])]))
        let pinAnn = mkMap.annotations.compactMap { $0 as? Marker }.first { $0.id == "swap" }!
        check(pinAnn !== badgeAnn && pinAnn.kind == .pin, "badge->pin should replace annotation")

        // 9. destroy() clears cached decoded images.
        check(mapView.imageCache.count > 0, "expected populated imageCache before destroy")
        view.destroy()
        check(mapView.imageCache.count == 0, "imageCache not cleared on destroy")
        module.destroy {}
    }

    private static func testUnboundSelectionPersistsAcrossUpdates() throws {
        var changes: [String] = []
        let events = ExactPackageEvents(send: { kind, text in if kind == 1 { changes.append(text) } }, size: { _ in })
        let module = MapsModule(context: ExactPackageContext(agent: true, session: "sel", changed: { _ in }, log: { _ in }, now: { 0 }))
        let twoMarkers: [[String: Any]] = [
            ["id": "ferry", "latitude": 37.7955, "longitude": -122.3937, "title": "Ferry"],
            ["id": "coit", "latitude": 37.8024, "longitude": -122.4058, "title": "Coit"],
        ]
        let view = try module.view("exact-map", id: "sel", props: base(["markers": try json(twoMarkers)]), events: events)
        let mapView = view as! MapView
        let mkMap = view.view as! PartedMap
        let selectedIds = { mkMap.selectedAnnotations.compactMap { ($0 as? Marker)?.id } }
        let ferry = mkMap.annotations.compactMap { $0 as? Marker }.first { $0.id == "ferry" }!

        // Simulate tapping `ferry` without binding `selected`.
        mkMap.selectAnnotation(ferry, animated: false)
        let ferryAnnView = mapView.mapView(mkMap, viewFor: ferry) ?? MKAnnotationView(annotation: ferry, reuseIdentifier: nil)
        ferryAnnView.annotation = ferry
        mapView.mapView(mkMap, didSelect: ferryAnnView)
        check(changes == ["ferry"], "tap should emit change ferry, got \(changes)")
        check(selectedIds() == ["ferry"], "ferry should be selected after tap, got \(selectedIds())")

        // Unrelated prop update with `selected` omitted must preserve the user's selection.
        try view.setProps(base(["markers": try json(twoMarkers), "apple.emphasisStyle": "muted"]))
        check(selectedIds() == ["ferry"], "unrelated prop update cleared unbound selection: \(selectedIds())")
        check(changes == ["ferry"], "unrelated prop update emitted unexpected change: \(changes)")

        // Updating markers while keeping `ferry` and omitting `selected` preserves the selection.
        let renamedMarkers: [[String: Any]] = [
            ["id": "ferry", "latitude": 37.7955, "longitude": -122.3937, "title": "Ferry"],
            ["id": "coit", "latitude": 37.8024, "longitude": -122.4058, "title": "Coit Tower"],
        ]
        try view.setProps(base(["markers": try json(renamedMarkers), "apple.emphasisStyle": "muted"]))
        check(selectedIds() == ["ferry"], "marker update keeping ferry cleared unbound selection: \(selectedIds())")

        // Authoring `selected` switches selection without emitting `change`, and clearing it deselects.
        try view.setProps(base(["markers": try json(renamedMarkers), "selected": "coit"]))
        check(selectedIds() == ["coit"], "authored selected=coit did not select coit: \(selectedIds())")
        check(changes == ["ferry"], "authored selected emitted unexpected change: \(changes)")
        try view.setProps(base(["markers": try json(renamedMarkers)]))
        check(selectedIds().isEmpty, "clearing authored selected did not deselect: \(selectedIds())")

        // Removing a user-selected marker while `selected` is omitted clears selection.
        mkMap.selectAnnotation(ferry, animated: false)
        mapView.mapView(mkMap, didSelect: ferryAnnView)
        check(selectedIds() == ["ferry"], "second tap did not select ferry: \(selectedIds())")
        try view.setProps(base(["markers": try json([renamedMarkers[1]])]))
        check(selectedIds().isEmpty, "removing tapped marker left stale selection: \(selectedIds())")

        // Authored `selected` targeting a marker that arrives on a later update selects once added.
        try view.setProps(base(["markers": try json([]), "selected": "coit"]))
        check(selectedIds().isEmpty, "empty markers should have no selection")
        try view.setProps(base(["markers": try json(renamedMarkers), "selected": "coit"]))
        check(selectedIds() == ["coit"], "deferred marker for authored selected was not selected: \(selectedIds())")

        view.destroy()
        module.destroy {}
    }
}
