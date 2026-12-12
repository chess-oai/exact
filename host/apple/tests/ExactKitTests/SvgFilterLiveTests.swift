import IOSurface
import QuartzCore
import XCTest
@testable import ExactKit
@testable import ExactEffects
@testable import ExactSvg

/// A live filter picture under load (LLP 1055.000 D14): two pictures
/// updated from the main thread faster than their draws land, at sizes
/// that change every time, their draws encoded on the pictures' queue with
/// the Metal chain's shared working textures. Run it under the Thread
/// Sanitizer too (`swift test --sanitize=thread --filter SvgFilterLiveTests`).
class SvgFilterLiveTests: XCTestCase {
    #if os(iOS) || os(tvOS)
    func testTextBaselineDoesNotDisableAFilteredAnimation() throws {
        guard SvgFilterGPU.metal != nil, SvgFilterMetal.shared != nil else { throw missing("metal", "no SVG filter GPU") }
        let region = [0, 0, 60, 40]
        let program = region + [1, 0, -1, -3] + region + [0, 2, 2]
        let shape: [String: Any] = ["id": 3, "o": 1,
            "p": [0, 0, 0, 1, 40, 0, 1, 40, 40, 1, 0, 40, 3], "f": [255, 0, 0, 255],
            "a": [["id": "fade", "k": "opacity", "v": [1, 0.2], "t": [0, 1], "d": 1, "n": -1, "s": 0]]]
        let filter: [String: Any] = ["id": 2, "g": 1, "o": 1, "c": [Any](),
            "fl": ["r": region, "k": 1, "p": program, "c": [shape]]]
        let text: [String: Any] = ["id": 4, "o": 1, "tx": [["bl": 2, "x": 45, "y": 20,
            "runs": [["t": "A", "fs": 12, "fw": 400, "f": [0, 0, 0, 255]]]]]]
        let payload: [String: Any] = ["box": region, "t": [1, 0, 0, 1, 0, 0], "els": [filter, text]]
        XCTAssertFalse(SvgBlend.requested(payload))
        let scene = SvgScene()
        defer { scene.reset() }
        scene.apply(payload, dark: false, clock: 500)
        SvgFilterLive.waitForDraws()
        func livePicture(_ layer: CALayer) -> Bool {
            if let contents = layer.contents, CFGetTypeID(contents as CFTypeRef) == IOSurfaceGetTypeID() { return true }
            return (layer.sublayers ?? []).contains { livePicture($0) }
        }
        XCTAssertTrue(livePicture(scene.root), "the filtered animation remains a live Core Animation picture")
    }

    func testPatternSubtreeAnimationsAndBlendsAreDetected() {
        let animatedChild: [String: Any] = ["id": 9, "o": 1, "p": [0, 0, 0, 1, 4, 4],
            "a": [["id": "spin", "k": "opacity", "v": [1, 0], "t": [0, 1], "d": 1, "n": -1, "s": 0]]]
        let blendedChild: [String: Any] = ["id": 10, "o": 1, "bl": 2, "p": [0, 0, 0, 1, 4, 4]]
        let fillPattern: [String: Any] = ["box": [0, 0, 20, 20], "t": [1, 0, 0, 1, 0, 0],
            "els": [["id": 1, "o": 1, "f": ["k": "pattern", "c": [animatedChild]]]]]
        let strokePattern: [String: Any] = ["box": [0, 0, 20, 20], "t": [1, 0, 0, 1, 0, 0],
            "els": [["id": 2, "o": 1, "s": ["k": "pattern", "c": [blendedChild]]]]]
        XCTAssertTrue(SvgFilterLive.animated(fillPattern), "animated pattern child under f is detected")
        XCTAssertTrue(SvgBlend.requested(strokePattern), "blended pattern child under s is detected")
    }
    #endif

    func testManyUpdatesLandTheLatestPicture() throws {
        guard SvgFilterGPU.metal != nil, SvgFilterMetal.shared != nil else { throw missing("metal", "no Metal device or SVG filter library") }
        let sub: [Float] = [-10, -10, 80, 70]
        let saturate: [Float] = [1.6, -0.6, -0.1, 0, 0, -0.2, 1.4, -0.1, 0, 0, -0.2, -0.6, 1.9, 0, 0, 0, 0, 0, 1, 0]
        let program: [Float] = sub + [2] + [0, -1, -3] + sub + [0, 2, 2] + [5, 0, -3] + sub + [0] + saturate
        func els(_ x: Double) -> [Any] {
            [["id": 1, "o": 1, "n": 1, "p": [0, 0, 0, 1, 40 + x, 0, 1, 40 + x, 30, 1, 0, 30, 3], "f": [220, 40, 40, 255],
              "w": 0, "cap": 0, "join": 0, "ml": 4, "rule": 0, "dash": [Any](), "ph": 0] as [String: Any]]
        }
        let pictures = [SvgFilterLive(layer: CALayer()), SvgFilterLive(layer: CALayer())]
        for i in 0..<300 {
            let grow = CGFloat(i % 17)
            for (n, p) in pictures.enumerated() {
                let rect = CGRect(x: -10, y: -10, width: 80 + grow, height: 70 + grow / 2)
                p.update(els: els(Double(i % 9 + n)), rect: rect, w: Int((rect.width * 2).rounded(.up)), h: Int((rect.height * 2).rounded(.up)),
                         k: 2, program: program, dark: false, fonts: nil, clock: Double(i), now: i == 0)
            }
            if i % 7 == 0 { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.001)) }
        }
        let end = Date(timeIntervalSinceNow: 10)
        while SvgFilterLive.inFlight > 0 && Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.005)) }
        XCTAssertEqual(SvgFilterLive.inFlight, 0)
        for p in pictures {
            XCTAssertNotNil(p.layer.contents, "a picture landed")
            XCTAssertTrue(CFGetTypeID(p.layer.contents as CFTypeRef) == IOSurfaceGetTypeID())
            XCTAssertEqual(p.layer.bounds.width, CGFloat(80 + 299 % 17), accuracy: 0.001, "the latest input's place")
        }
    }

    /// A live SVG filter draw that installs a surface notifies `workEnded` with
    /// `changedScreen: true` so startup clears any pending candidate vsync.
    func testAShowingSVGPictureNotifiesWorkEndedWithChangedScreen() throws {
        guard SvgFilterGPU.metal != nil, SvgFilterMetal.shared != nil else { throw missing("metal", "no Metal device or SVG filter library") }
        let session = ExactApp.shared.makeSession(label: "svg-picture-work-ended")
        defer { session.destroy() }
        var observed: [Bool] = []
        ExactSession.onWorkEndedForTests = { s, changed in
            if s === session { observed.append(changed) }
        }
        defer { ExactSession.onWorkEndedForTests = nil }

        let picture = SvgFilterLive(layer: CALayer())
        let shape: [String: Any] = ["id": 1, "o": 1, "n": 1, "p": [0, 0, 0, 1, 40, 0, 1, 40, 30, 1, 0, 30, 3],
                                    "f": [220, 40, 40, 255], "w": 0, "cap": 0, "join": 0, "ml": 4, "rule": 0,
                                    "dash": [Any](), "ph": 0]
        let sub: [Float] = [-10, -10, 80, 70]
        let saturate: [Float] = [1.6, -0.6, -0.1, 0, 0, -0.2, 1.4, -0.1, 0, 0, -0.2, -0.6, 1.9, 0, 0, 0, 0, 0, 1, 0]
        let program: [Float] = sub + [2] + [0, -1, -3] + sub + [0, 2, 2] + [5, 0, -3] + sub + [0] + saturate
        picture.update(els: [shape], rect: CGRect(x: -10, y: -10, width: 80, height: 70), w: 160, h: 140, k: 2,
                       program: program, dark: false, fonts: nil, clock: nil)
        let end = Date(timeIntervalSinceNow: 10)
        while (SvgFilterLive.inFlight > 0 || !observed.contains(true)) && Date() < end {
            RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.005))
        }
        XCTAssertEqual(SvgFilterLive.inFlight, 0)
        XCTAssertNotNil(picture.layer.contents, "the picture landed")
        XCTAssertTrue(observed.contains(true), "an SVG picture that installed pixels must report changedScreen: true")
    }
}
