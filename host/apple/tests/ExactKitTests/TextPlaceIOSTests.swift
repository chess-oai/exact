#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// A paragraph's box moves and resizes with UIKit. Its ink and cast keep
/// their place, including when its words dissolve into a new wrap.
final class TextPlaceIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?

    override func tearDown() {
        session?.destroy()
        window?.isHidden = true
        window = nil
        session = nil
        super.tearDown()
    }

    /// A paragraph `style` `width` points wide in a 400-point window, its content box `box`, painted and shown.
    private func paragraph(_ label: String, text: String? = nil, runs: [InlineText] = [], style: [String: Any] = [:],
                           width: Double = 400, height: Double = 40, box: [Double]) throws -> (Presenter, NodeView) {
        session?.destroy()
        window?.isHidden = true
        let session = ExactApp.shared.makeSession(label: label)
        self.session = session
        let p = session.presenter
        // A scene's window, whose layers Core Animation commits
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow()
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        self.window = window
        var paint: [String: Any] = ["font_size": 20.0]
        paint.merge(style) { $1 }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": text.map { ["text": $0] } ?? [:], "style": paint],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": max(400, height)],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": width, "h": height],
            ["op": "fieldContent", "id": 2, "rect": box],
        ]))
        let node = try XCTUnwrap(p.views[2])
        if !runs.isEmpty { p.applyParagraph(2, runs) }
        p.paintVisibleText()
        p.textRasters.settleVisible([node])
        // A frame shows it: its ink has a presentation copy, and the view is
        // shown (`Presenter.unshown`), so UIKit's animations move it
        waitFor("the paragraph is painted and shown") { node.textRasterLayer?.presentation() != nil && node.shown == .showed }
        XCTAssertTrue(node.textRasterReady, "painted")
        XCTAssertEqual(node.shown, .showed, "shown")
        return (p, node)
    }

    /// Where the words are in their view, whatever layers hold them.
    private func words(_ node: NodeView) throws -> CGRect {
        let ink = try XCTUnwrap(node.textRasterLayer)
        return node.layer.convert(ink.frame, from: ink.superlayer)
    }

    /// The animation that moves the words, on any layer between them and their view.
    private func slide(_ node: NodeView) -> CAAnimation? {
        guard let ink = node.textRasterLayer else { return nil }
        return sequence(first: ink, next: \.superlayer).prefix { $0 !== node.layer }.lazy.compactMap { layer in
            (layer.animationKeys() ?? []).filter { $0.hasPrefix("position") }.compactMap { layer.animation(forKey: $0) }.first
        }.first
    }

    private func place(_ node: NodeView) throws -> CGPoint {
        if let box = node.textBoxLayer { return box.frame.origin }
        let ink = try XCTUnwrap(node.textRasterLayer), inBox = try XCTUnwrap(node.specs).inkFrame
        return CGPoint(x: ink.frame.minX - inBox.minX, y: ink.frame.minY - inBox.minY)
    }

    /// The Landmarks port's heading, its padding following the list's
    /// clearance as the sidebar comes in: the words keep their pixels and
    /// move with the animation from where they were, as a label's frame
    /// would.
    func testAParagraphWhoseBoxMovesKeepsItsPixelsAndMovesInTheAnimation() throws {
        let (p, node) = try paragraph("text-box-moves", text: "Collections", box: [26, 0, 300, 40])
        let pixels = try XCTUnwrap(node.textRaster), before = try words(node)
        UIView.animate(withDuration: 0.5) {
            p.apply(wireBatch([["op": "fieldContent", "id": 2, "rect": [46.0, 0.0, 300.0, 40.0]]]))
        }
        p.paintVisibleText()
        p.textRasters.settleVisible([node]) // a worker's pixels, if it painted them again
        XCTAssertTrue(node.textRaster?.object === pixels.object, "not painted again")
        XCTAssertEqual(try words(node).minX - before.minX, 20, accuracy: 0.01, "the words are where the box is")
        let moving = try XCTUnwrap(slide(node), "they move inside the animation")
        XCTAssertEqual(moving.duration, 0.5, accuracy: 0.01, "UIKit's")
        let lines = try XCTUnwrap(node.textBoxLayer?.lines)
        XCTAssertFalse(lines.masksToBounds, "position alone never clips the ink")
    }

    /// A box that moves by a fraction of a pixel stays on the device's pixel
    /// grid, as a label's frame does: its glyphs are as crisp as before.
    func testATextsBoxIsOnThePixelGrid() throws {
        let (p, node) = try paragraph("text-box-grid", text: "Collections", box: [10.2, 3.1, 300, 30])
        let scale = try XCTUnwrap(node.textRasterKey).scale
        let ink = try XCTUnwrap(node.textRasterLayer), box = try place(node)
        for edge in [box.x, box.y, ink.frame.minX, ink.frame.minY] {
            XCTAssertEqual(edge * scale, (edge * scale).rounded(), accuracy: 1e-6, "on the grid")
        }
        XCTAssertEqual(box.x, 10.2, accuracy: 0.5 / scale, "the nearest pixel to the box")
        p.apply(wireBatch([["op": "fieldContent", "id": 2, "rect": [20.55, 3.1, 300.0, 30.0]]]))
        XCTAssertEqual(try place(node).x * scale, (try place(node).x * scale).rounded(), accuracy: 1e-6)
        XCTAssertEqual(try place(node).x, 20.55, accuracy: 0.5 / scale)
        // From the view's absolute origin, as its own edges are: a view laid out at 0.2 with its box 0.2 in is drawn at 0.4's pixel.
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 0.2, "y": 0.0, "w": 400.0, "h": 30.0],
                           ["op": "fieldContent", "id": 2, "rect": [0.2, 3.1, 300.0, 30.0]]]))
        XCTAssertEqual(node.frame.minX + (try place(node).x), PixelGrid.round(0.4, scale: scale), accuracy: 1e-6)
    }

    /// A tall paragraph's band is of its box's rows: moved, the box keeps the
    /// band and carries it, as it does whole pixels.
    func testATallParagraphsBandMovesWithItsBox() throws {
        let text = String(repeating: "The measured page draws its words once and moves them as a label moves. ", count: 260)
        let (p, node) = try paragraph("text-box-band", text: text, height: 6000, box: [16, 0, 360, 6000])
        let key = try XCTUnwrap(node.textRasterKey)
        XCTAssertNotNil(key.clip, "a band")
        let pixels = try XCTUnwrap(node.textRaster), before = try words(node)
        UIView.animate(withDuration: 0.5) {
            p.apply(wireBatch([["op": "fieldContent", "id": 2, "rect": [36.0, 0.0, 360.0, 6000.0]]]))
        }
        p.paintVisibleText()
        _ = p.refreshVisibleText()
        p.textRasters.settleVisible([node])
        XCTAssertTrue(node.textRaster?.object === pixels.object, "the band is kept")
        XCTAssertEqual(node.textRasterKey?.clip?.minY, key.clip?.minY, "its rows")
        XCTAssertEqual(node.textRasterKey?.clip?.maxY, key.clip?.maxY, "its rows")
        XCTAssertEqual(try words(node).minX - before.minX, 20, accuracy: 0.01)
        XCTAssertNotNil(slide(node), "it moves inside the animation")
    }

    /// A tall paragraph whose band holds only its padding (its box far below
    /// the port) has pixels for that band, no ink in them: not a failure that
    /// hands the paragraph to UIKit's backing store.
    func testABandOfOnlyPaddingIsPaintedNotFailed() throws {
        let text = String(repeating: "Words far below the port. ", count: 200)
        let (_, node) = try paragraph("text-box-padding-band", text: text, height: 6000, box: [16, 5000, 360, 1000])
        XCTAssertNotNil(node.textRasterKey?.clip, "a band")
        XCTAssertFalse(node.textRasterFailed, "pixels for the band, not UIKit's backing store")
    }

    /// A kept image whose ink a narrow view cut does not keep a wider view's,
    /// which it cannot serve, out of the cache: the wider one replaces it.
    func testAWiderViewsLabelReplacesANarrowOnesInTheCache() throws {
        let session = ExactApp.shared.makeSession(label: "text-box-kept")
        self.session = session
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        self.window = window
        // About 440 points of ink: past a 20-point view's limit (its bounds and 256 points), within a 400-point one's
        let label = String(repeating: "M", count: 60), style: [String: Any] = ["font_size": 10.0, "white_space": "nowrap"]
        var ops: [[String: Any]] = [["op": "create", "id": 1, "kind": "view"]]
        for (id, width) in [(2, 20.0), (3, 400.0), (4, 400.0)] {
            ops += [["op": "create", "id": id, "kind": "text", "props": ["text": label], "style": style],
                    ["op": "frame", "id": id, "x": 0.0, "y": Double(id) * 20, "w": width, "h": 12.0],
                    ["op": "fieldContent", "id": id, "rect": [0, 0, 20, 12]]]
        }
        ops += [["op": "children", "id": 1, "ids": [2, 3, 4]], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0]]
        p.apply(wireBatch(ops))
        let narrow = try XCTUnwrap(p.views[2]), wide = try XCTUnwrap(p.views[3]), again = try XCTUnwrap(p.views[4])
        for node in [narrow, wide] {
            node.dropTextRaster()
            p.textRasters.ensure(node, urgent: true)
            XCTAssertTrue(node.textRasterReady)
        }
        XCTAssertLessThan(try words(narrow).maxX, try words(wide).maxX - 100, "the narrow view cut its ink")
        again.dropTextRaster()
        RegionTextExecutor.queue.isSuspended = true
        defer { RegionTextExecutor.queue.isSuspended = false }
        p.textRasters.ensure(again, urgent: false)
        XCTAssertTrue(again.textRasterReady, "the wider view's kept pixels, at once")
        XCTAssertEqual(p.textRasters.inFlight, 0, "nothing painted again")
    }

    /// A band holds the view's columns (`TextRasterJob.bandColumns`): a line
    /// a negative `text-indent` takes into the padding is whole.
    func testATallParagraphsBandHoldsALineInItsPadding() throws {
        let text = String(repeating: "The measured page draws its words once and moves them as a label moves. ", count: 260)
        let (_, node) = try paragraph("text-box-indent", text: text, style: ["text_indent": -100.0], height: 6000, box: [100, 0, 280, 6000])
        XCTAssertNotNil(node.textRasterKey?.clip, "a band")
        XCTAssertLessThan(try words(node).minX, 4, "its first line starts in the padding, at the view's edge")
    }

    /// A line a negative `text-indent` starts far into the padding keeps its
    /// ink, which the view's bounds hold (`TextRasterKey.room`), and a tall
    /// paragraph's band holds the view's rows: a line height tighter than
    /// the font puts its first glyphs well above its box.
    func testInkFarIntoThePaddingIsKept() throws {
        let (_, node) = try paragraph("text-box-far", text: "Collections of landmarks", style: ["text_indent": -320.0], height: 40, box: [320, 0, 80, 40])
        XCTAssertLessThan(try words(node).minX, 4, "its first line starts at the view's edge")
        let text = String(repeating: "Tight lines of large type. ", count: 400)
        let (_, tall) = try paragraph("text-box-tight", text: text, style: ["font_size": 200.0, "line_height": "20px"], height: 6000, box: [16, 100, 360, 5900])
        XCTAssertNotNil(tall.textRasterKey?.clip, "a band")
        XCTAssertLessThan(try words(tall).minY, 100 - 40, "its first glyphs rise well above its box")
    }

    /// A line that runs past its box into the padding keeps its ink there, as
    /// the box's own padding would show it; a tall paragraph's band keeps a
    /// line a negative `text-indent` starts far into the padding.
    func testALineRunningIntoThePaddingKeepsItsInk() throws {
        let (_, node) = try paragraph("text-box-nowrap", text: String(repeating: "M", count: 22), style: ["white_space": "nowrap"], box: [0, 0, 80, 40])
        XCTAssertGreaterThan(try words(node).maxX, 340, "its line's ink, past the box")
        let text = String(repeating: "The measured page draws its words once and moves them as a label moves. ", count: 260)
        let (_, tall) = try paragraph("text-box-band-far", text: text, style: ["text_indent": -320.0], height: 6000, box: [320, 0, 80, 6000])
        XCTAssertNotNil(tall.textRasterKey?.clip, "a band")
        XCTAssertLessThan(try words(tall).minX, 4, "its first line starts at the view's edge")
    }

    /// Lines that overflow a short box into its padding keep their ink, as
    /// the padding shows them; an overflowing right-to-left line, which
    /// starts far before its box, keeps a bitmap no wider than the view and
    /// `maxInkOverflow` to either side (`TextRasterKey.room`).
    func testOverflowingLinesKeepTheirInkInABoundedBitmap() throws {
        let lines = (1...20).map { "Line \($0)" }.joined(separator: "\n")
        let (_, short) = try paragraph("text-box-overflow", text: lines, style: ["white_space": "pre", "line_height": "20px"], height: 400, box: [0, 0, 400, 20])
        XCTAssertGreaterThan(try words(short).maxY, 380, "its last line, near the view's bottom")
        let (_, rtl) = try paragraph("text-box-rtl", text: String(repeating: "M", count: 10_000), style: ["white_space": "nowrap", "direction": "rtl"], box: [0, 0, 300, 40])
        let pixels = try XCTUnwrap(rtl.textRaster), scale = try XCTUnwrap(rtl.textRasterKey).scale
        XCTAssertLessThanOrEqual(CGFloat(pixels.width), (400 + 2 * TextRasterJob.maxInkOverflow) * scale + 2, "bounded across")
    }

    /// Ink the view's bounds cut (a line running past them) is painted again,
    /// in the frame that shows it, when the view grows to show more of it:
    /// the old pixels do not answer for the larger view, and kept pixels cut
    /// so serve no larger view. A box that only moves in its view keeps its
    /// pixels (`testAParagraphWhoseBoxMovesKeepsItsPixelsAndMovesInTheAnimation`).
    /// The type is small enough for the cut line's pixels to be kept.
    func testInkTheViewCutIsPaintedAgainWhenTheViewGrows() throws {
        let (p, node) = try paragraph("text-box-grows", text: String(repeating: "M", count: 175), style: ["white_space": "nowrap", "font_size": 7.0], box: [0, 0, 80, 40])
        XCTAssertLessThanOrEqual(try words(node).maxX, 400 + TextRasterJob.maxInkOverflow + 1, "cut past the view")
        let window = try XCTUnwrap(self.window)
        window.frame.size.width = 1000
        p.viewport.frame = window.bounds
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 1000.0, "h": 400.0], ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 800.0, "h": 40.0]]))
        p.paintVisibleText()
        XCTAssertGreaterThan(try words(node).maxX, 400 + TextRasterJob.maxInkOverflow + 100, "more of the line, before any worker")
    }

    /// Flex text's lines move down their box (`textOffset`) with no frame or
    /// content-box op: the words move with the animation.
    func testLinesMovedDownTheirBoxMoveInTheAnimation() throws {
        let (p, node) = try paragraph("text-box-offset", text: "Collections", height: 60, box: [26, 0, 300, 60])
        let before = try words(node)
        UIView.animate(withDuration: 0.5) {
            p.apply(wireBatch([["op": "props", "id": 2, "set": ["textOffset": "10"]]]))
        }
        XCTAssertEqual(try words(node).minY - before.minY, 10, accuracy: 0.01)
        XCTAssertNotNil(slide(node))
    }

    /// An HDR shadow's cast, a layer of its own under the ink, is in the
    /// text's box with it: one move carries both.
    func testAnHDRShadowsCastMovesWithItsInk() throws {
        let hdr: [String: Any] = ["cs": [["s": "srgb-linear", "v": [4.0, 4.0, 4.0, 1.0]]], "c": [255.0, 255.0, 255.0, 255.0]]
        let (p, node) = try paragraph("text-box-cast", text: "HDR", style: ["text_shadow": ["o": [3.0, 3.0], "b": 0.0, "c": hdr]], box: [26, 0, 300, 40])
        let ink = try XCTUnwrap(node.textRasterLayer), cast = try XCTUnwrap(ink.textCast)
        XCTAssertTrue(cast.superlayer === ink.superlayer, "beside the ink, in the text's box")
        let pixels = try XCTUnwrap(node.textRaster), before = node.layer.convert(cast.frame, from: cast.superlayer)
        UIView.animate(withDuration: 0.5) {
            p.apply(wireBatch([["op": "fieldContent", "id": 2, "rect": [46.0, 0.0, 300.0, 40.0]]]))
        }
        p.paintVisibleText()
        p.textRasters.settleVisible([node]) // a worker's pixels, if it painted them again
        XCTAssertTrue(node.textRaster?.object === pixels.object)
        XCTAssertTrue(ink.textCast === cast)
        XCTAssertEqual(node.layer.convert(cast.frame, from: cast.superlayer).minX - before.minX, 20, accuracy: 0.01)
        XCTAssertNotNil(slide(node))
    }
    private static let fuji = "When seen at a distance, Mount Fuji presents a beautiful, nearly symmetric, often snow-capped profile and is Japan's tallest and most iconic mountain."

    func testFirstSpringRewrapDissolvesFromTheVisibleCoverage() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "Core Animation draws the dissolve in a scene's window") }
        let leading = "MMMMMM "
        let rest = Array(repeating: "MMMMMM", count: 5).joined(separator: " ")
        for (reverses, recolors) in [(false, false), (true, false), (false, true)] {
            let runs = [
                InlineText(id: 10, parent: 2, props: ["text": leading], style: InlineStyle(), handlers: [], paints: true),
                InlineText(id: 11, parent: 2, props: ["text": rest], style: InlineStyle(), handlers: [], paints: true),
            ]
            let (p, node) = try paragraph("text-first-dissolve", runs: runs, height: 180, box: [16, 20, 368, 160])
            XCTAssertTrue(node.textRasterLayer is CoverageLayer)
            let window = try XCTUnwrap(window)
            p.viewport.backgroundColor = .white
            CATransaction.flush()
            let strip = CGRect(x: 275, y: 20, width: 20, height: 26)
            let wide = stripDarkness(in: window, area: strip)
            XCTAssertGreaterThan(wide, 1_000, "the wide line reaches the strip before the resize")
            stop(p)
            var change = Array(geometry(168, height: 160, top: 20).reversed())
            if recolors {
                change.append(["op": "paragraph", "id": 2, "runs": [
                    ["id": 10, "parent": 2, "paint": true, "props": ["text": leading], "style": ["text_color": [180.0, 0, 0, 255]]],
                    ["id": 11, "parent": 2, "paint": true, "props": ["text": rest], "style": [:]],
                ]])
            }
            spring(p, change)
            XCTAssertEqual(node.textRasterLayer is CoverageLayer, !recolors)
            let box = try XCTUnwrap(node.textBoxLayer)
            let animation = try resize(box)

            stop(p, at: animation.beginTime + 0.025)
            let fading = stripDarkness(in: window, area: strip)
            XCTAssertGreaterThan(fading, wide / 3, "the first dissolve starts with the wide wrap on screen")
            XCTAssertLessThan(fading, wide * 9 / 10, "the wide wrap is already fading")
            if reverses {
                spring(p, Array(geometry(368, height: 160, top: 20).reversed()))
                CATransaction.flush()
                XCTAssertEqual(stripDarkness(in: window, area: strip), fading, accuracy: wide / 10,
                               "the return starts from the fading glyphs on screen")
            } else {
                stop(p, at: animation.beginTime + 0.15)
                XCTAssertLessThan(stripDarkness(in: window, area: strip), wide / 20, "the outer word clears early in the spring")
            }
        }
    }

    func testRewrappedPicturesDissolveWholeOutsideTheTravellingBox() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "Core Animation draws the dissolve in a scene's window") }
        let window = UIWindow(windowScene: scene), root = UIViewController()
        self.window = window
        root.view.backgroundColor = .white
        window.rootViewController = root
        let presenter = Presenter()
        let paragraph = NodeView(id: 1, kind: "text", presenter: presenter)
        paragraph.frame = CGRect(x: 30, y: 100, width: 288, height: 160)
        root.view.addSubview(paragraph)
        let text = TextBoxView(), ink = InkLayer()
        paragraph.textMore.rasterView = text
        paragraph.textBoxLayer = text.box
        paragraph.mountTextBox()
        text.inks.addSublayer(ink)
        ink.anchorPoint = .zero
        let words = Array(repeating: "MMMMMMMM", count: 6).joined(separator: " ") as NSString
        let font = try XCTUnwrap(UIFont(name: "Menlo-Regular", size: 20))
        func paint(_ width: CGFloat) {
            text.frame.size = CGSize(width: width, height: 160)
            ink.bounds = text.bounds
            ink.contents = UIGraphicsImageRenderer(bounds: ink.bounds).image { _ in
                words.draw(with: ink.bounds, options: .usesLineFragmentOrigin,
                           attributes: [.font: font, .foregroundColor: UIColor.black], context: nil)
            }.cgImage
            text.box.placeLines(around: ink.bounds, paintedFor: ink.bounds.size)
        }
        func publish(_ width: CGFloat) {
            paint(width)
            text.box.showNewPixels(sameWords: true)
        }
        window.makeKeyAndVisible()
        paint(368)
        let widePixels = try XCTUnwrap(ink.contents)
        CATransaction.flush()
        waitFor("the old lines are in the window") { ink.presentation() != nil }
        // The third word on the old first line, past the moving box and the new line
        let strip = CGRect(x: 319, y: 100, width: 16, height: 25)
        func darkness(in area: CGRect = strip) -> Int {
            stripDarkness(in: window, area: area)
        }

        let before = darkness()
        XCTAssertGreaterThan(before, 1_000, "the old word fills the strip")
        let clock = root.view.layer
        func seek(_ time: CFTimeInterval) {
            clock.speed = 0
            clock.beginTime = 0
            clock.timeOffset = time
            CATransaction.flush()
        }
        func resume(at time: CFTimeInterval) {
            clock.beginTime = CACurrentMediaTime() - time
            clock.timeOffset = 0
            clock.speed = 1
            CATransaction.flush()
        }
        let springStart = CACurrentMediaTime()
        seek(springStart)
        let slowedSpring = CASpringAnimation(keyPath: "bounds.size")
        slowedSpring.isAdditive = true
        slowedSpring.fromValue = NSValue(cgSize: CGSize(width: 200, height: 0))
        slowedSpring.toValue = NSValue(cgSize: .zero)
        slowedSpring.duration = 1
        slowedSpring.speed = 0.5
        text.frame.size.width = 168
        text.box.add(slowedSpring, forKey: "bounds.size")
        text.box.placeLines(around: ink.bounds, paintedFor: ink.bounds.size)
        CATransaction.flush()
        let publication = springStart + 0.08
        seek(publication)
        let beforePaint = try XCTUnwrap(text.box.presentation()).bounds.width
        XCTAssertLessThan(beforePaint, 367, "the box has already started moving when paint arrives")
        XCTAssertEqual(darkness(), before, accuracy: before / 20, "the old word is visible through the pending clip")
        publish(168)
        CATransaction.flush()
        seek(publication + 0.04)
        let stillFading = darkness()
        XCTAssertGreaterThan(stillFading, before / 5, "the late paint still dissolves from the visible word")
        XCTAssertLessThan(stillFading, before * 9 / 10, "the old word is fading after publication")
        seek(publication + 0.12)
        XCTAssertEqual(darkness(), 0, accuracy: before / 20, "the strip clears within 120 ms on the box's clock")
        XCTAssertGreaterThan(try XCTUnwrap(text.box.presentation()).bounds.width, 168, "the slowed spring is still moving")
        text.box.removeAllAnimations()
        paint(368)
        CATransaction.flush()

        func narrowWithoutPaint() throws -> CAPropertyAnimation {
            UIView.animate(withDuration: 0.4, delay: 0, options: .curveLinear) {
                text.frame.size.width = 168
                text.box.placeLines(around: ink.bounds, paintedFor: ink.bounds.size)
            }
            let animation = try resize(text.box)
            seek(animation.beginTime + animation.duration / 2)
            return animation
        }
        for width: CGFloat in [368, 367] {
            paint(368)
            CATransaction.flush()
            let pendingNarrowing = try narrowWithoutPaint()
            let pendingTurn = pendingNarrowing.beginTime + pendingNarrowing.duration / 2
            XCTAssertLessThan(try XCTUnwrap(text.box.presentation()).frame.maxX + paragraph.frame.minX, strip.minX)
            XCTAssertEqual(darkness(), 0, "the travelling box clips the old line before the paint arrives")

            UIView.animate(withDuration: 0.4, delay: 0, options: .curveLinear) {
                text.frame.size.width = width
                text.box.placeLines(around: ink.bounds, paintedFor: ink.bounds.size)
            }
            CATransaction.flush()
            XCTAssertLessThan(try XCTUnwrap(text.box.presentation()).frame.maxX + paragraph.frame.minX, strip.minX)
            XCTAssertEqual(darkness(), 0, "the old raster stays clipped when the resize reverses before repaint")

            if width == 368 {
                ink.contents = widePixels
                text.box.showNewPixels(sameWords: true)
            } else {
                publish(width)
            }
            CATransaction.flush()
            XCTAssertEqual(darkness(), 0, "the \(width)-point return starts from the pixels on screen")
            seek(pendingTurn + 0.1)
            XCTAssertLessThan(try XCTUnwrap(text.box.presentation()).frame.maxX + paragraph.frame.minX, strip.minX)
            let returning = darkness()
            XCTAssertGreaterThan(returning, before / 10, "the whole word fades in ahead of the edge")
            XCTAssertLessThan(returning, before / 2, "the returning word is still fading in")
            text.box.removeAllAnimations()
            CATransaction.flush()
        }
        paint(368)
        CATransaction.flush()

        let animation = try narrowWithoutPaint()
        publish(168)
        CATransaction.flush()
        seek(animation.beginTime + animation.duration * 0.55)
        let fading = darkness()
        XCTAssertGreaterThan(fading, before / 4, "the old word is still visible beyond the travelling box")
        XCTAssertLessThan(fading, before * 3 / 4, "the old word has faded")

        let inside = CGRect(x: 302, y: strip.minY, width: 16, height: strip.height)
        let visible = darkness(in: inside)
        XCTAssertGreaterThan(visible, 1_000, "the old word still reaches the authored edge")
        paragraph.applyStyle(["overflow_x": "hidden", "overflow_y": "hidden"])
        CATransaction.flush()
        XCTAssertEqual(darkness(), 0, "authored overflow clips the same fading picture")
        XCTAssertGreaterThan(darkness(in: inside), visible * 9 / 10, "the portion inside the authored edge still shows")

        paragraph.applyStyle([:])
        text.box.removeAllAnimations()
        CATransaction.flush()
        XCTAssertEqual(darkness(), 0, "the word leaves the strip when the fade ends")

        let held = UIViewPropertyAnimator(duration: 0.4, curve: .linear) {
            text.frame.size.width = 368
            text.box.placeLines(around: ink.bounds, paintedFor: ink.bounds.size)
        }
        held.startAnimation()
        held.pauseAnimation()
        held.fractionComplete = 0.5
        XCTAssertEqual(try resize(text.box).speed, 0)
        publish(368)
        CATransaction.flush()
        let heldFade = try XCTUnwrap(text.inks.animation(forKey: kCATransition))
        seek(heldFade.beginTime + heldFade.duration / 2)
        let heldWidth = try XCTUnwrap(text.box.presentation()).bounds.width
        XCTAssertLessThan(heldWidth + paragraph.frame.minX, strip.minX)
        XCTAssertEqual(darkness(), before / 2, accuracy: before / 10, "the whole incoming word fades in past the held edge")

        paragraph.applyStyle(["overflow_x": "hidden", "overflow_y": "hidden"])
        CATransaction.flush()
        XCTAssertEqual(darkness(), 0, "authored overflow clips the incoming picture too")
        paragraph.applyStyle([:])

        resume(at: heldFade.beginTime + heldFade.duration)
        waitFor("the dissolve ends while the widening is held", cap: 5) {
            text.inks.animation(forKey: kCATransition) == nil
        }
        XCTAssertEqual(try XCTUnwrap(text.box.presentation()).bounds.width, heldWidth, accuracy: 0.02)
        XCTAssertEqual(darkness(), before, accuracy: before / 20, "the whole word stays visible when the dissolve ends")
        held.stopAnimation(true)
        text.box.removeAllAnimations()
        CATransaction.flush()
        XCTAssertLessThanOrEqual(abs(darkness() - before), before / 20, "the word is whole again at the wide size")

        seek(clock.convertTime(CACurrentMediaTime(), from: nil))
        UIView.animate(withDuration: 0.4, delay: 0, options: .curveLinear) {
            publish(168)
        }
        let narrowing = try resize(text.box)
        let turn = narrowing.beginTime + narrowing.duration * 0.55
        seek(turn)
        let atTurn = darkness()
        XCTAssertGreaterThan(atTurn, before / 4)
        XCTAssertLessThan(atTurn, before * 3 / 4)
        UIView.animate(withDuration: 1, delay: 0, options: .curveLinear) {
            publish(368)
        }
        CATransaction.flush()
        XCTAssertLessThan(try XCTUnwrap(text.box.presentation()).bounds.width + paragraph.frame.minX, strip.minX)
        XCTAssertLessThanOrEqual(abs(darkness() - atTurn), before / 10, "the reversal starts from the fading word on screen")
        seek(turn + narrowing.duration * 0.25)
        XCTAssertLessThan(try XCTUnwrap(text.box.presentation()).bounds.width + paragraph.frame.minX, strip.minX)
        XCTAssertLessThan(darkness(), before * 3 / 4, "the wide wrap cannot make the third word opaque past the turning edge")

        XCTAssertGreaterThan(darkness(), before / 20, "the wide picture is visible beyond the turning edge")

        text.box.removeAllAnimations()
        paint(168)
        CATransaction.flush()
        UIView.animate(withDuration: 0.4, delay: 0, options: .curveLinear) {
            publish(368)
        }
        let widening = try resize(text.box)
        let retargetTime = widening.beginTime + widening.duration / 2
        seek(retargetTime)
        XCTAssertEqual(darkness(), before / 2, accuracy: before / 10, "the wide paint fades past the moving edge")

        let narrowingDuration = 20.0
        UIView.animate(withDuration: narrowingDuration, delay: 0, options: .curveLinear) {
            text.frame.size.width = 200
            text.box.placeLines(around: ink.bounds, paintedFor: ink.bounds.size)
        }
        CATransaction.flush()
        // Resume past the dissolve's end with time left on the retargeted resize
        resume(at: retargetTime + narrowingDuration * 0.75)
        waitFor("the dissolve ends before the next paint", cap: 5) {
            text.inks.animation(forKey: kCATransition) == nil
        }
        waitFor("the travelling clip holds the pending paint", cap: 5) {
            text.box.lines?.presentation()?.masksToBounds == true
        }
        let shown = try XCTUnwrap(text.box.presentation())
        XCTAssertGreaterThan(shown.bounds.width, 200, "the retargeted box is still narrowing")
        XCTAssertLessThan(shown.frame.maxX + paragraph.frame.minX, strip.minX)
        XCTAssertEqual(darkness(), 0, "the wide ink stops at the travelling edge while the next paint is pending")
    }

    func testCoverageRepaintFadesWholeDuringAHeldWidening() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "Core Animation draws the held box in a scene's window") }
        let word = String(repeating: "M", count: 9)
        func runs(firstColor: [Double]) throws -> [InlineText] {
            var first = InlineStyle(), second = InlineStyle()
            try first.set("font_size", .number(20))
            try second.set("font_size", .number(20))
            try first.set("text_color", .array(firstColor.map { .number($0) }))
            try second.set("text_color", .array([0, 0, 0, 255].map { .number($0) }))
            return [InlineText(id: 10, parent: 2, props: ["text": word + " "], style: first, handlers: [], paints: true),
                    InlineText(id: 11, parent: 2, props: ["text": word], style: second, handlers: [], paints: true)]
        }
        let (p, node) = try paragraph("text-held-coverage", runs: runs(firstColor: [180, 0, 0, 255]),
                                      height: 260, box: [0, 100, 168, 160])
        let window = try XCTUnwrap(window)
        p.viewport.backgroundColor = .white
        let box = try XCTUnwrap(node.textBoxLayer)
        XCTAssertFalse(node.textRasterLayer is CoverageLayer, "the two colours use an RGBA raster")
        let strip = CGRect(x: 282, y: 100, width: 12, height: 30)
        stop(p)
        let held = UIViewPropertyAnimator(duration: 0.4, curve: .linear) {
            p.apply(wireBatch(self.geometry(368, height: 160, left: 0, top: 100)))
        }
        held.startAnimation()
        defer { if held.state == .active { held.stopAnimation(true) } }
        held.pauseAnimation()
        held.fractionComplete = 0.5
        XCTAssertEqual(try resize(box).speed, 0)
        let heldWidth = try XCTUnwrap(box.presentation()).bounds.width
        XCTAssertLessThan(heldWidth, strip.minX)
        XCTAssertEqual(stripDarkness(in: window, area: strip), 0, "the held edge clips the strip before publication")

        p.applyParagraph(2, try runs(firstColor: [0, 0, 0, 255]))
        p.paintVisibleText()
        p.textRasters.settleVisible([node])
        CATransaction.flush()
        XCTAssertTrue(node.textRasterLayer is CoverageLayer, "the same words now use coverage")
        XCTAssertEqual(stripDarkness(in: window, area: strip), 0, "coverage publication keeps the held strip clear")
        XCTAssertTrue(node.textBoxLayer === box, "the replacement stays in the held box")
        let fade = try XCTUnwrap(box.inks?.animation(forKey: kCATransition))
        stop(p, at: fade.beginTime + fade.duration / 2)
        let fading = stripDarkness(in: window, area: strip)
        XCTAssertGreaterThan(fading, 1_000, "the coverage word fades beyond the held edge")

        let clock = p.viewport.layer
        clock.beginTime = CACurrentMediaTime() - (fade.beginTime + fade.duration)
        clock.timeOffset = 0
        clock.speed = 1
        CATransaction.flush()
        waitFor("the dissolve completes with the box still held") {
            box.inks?.animation(forKey: kCATransition) == nil
        }
        XCTAssertEqual(try XCTUnwrap(box.presentation()).bounds.width, heldWidth, accuracy: 0.02)
        let settled = stripDarkness(in: window, area: strip)
        XCTAssertGreaterThan(settled, fading, "coverage is fully visible after the dissolve ends")
        let scrubTime = clock.convertTime(CACurrentMediaTime(), from: nil)
        clock.beginTime = 0
        stop(p, at: scrubTime)
        held.fractionComplete = 0.53
        CATransaction.flush()
        let scrubbedWidth = try XCTUnwrap(box.presentation()).bounds.width
        XCTAssertGreaterThan(scrubbedWidth, heldWidth)
        XCTAssertLessThan(scrubbedWidth, strip.minX)
        XCTAssertEqual(stripDarkness(in: window, area: strip), settled, accuracy: settled / 20,
                       "scrubbing keeps the finished word visible past the edge")

        held.continueAnimation(withTimingParameters: nil, durationFactor: 1)
        XCTAssertGreaterThan(try resize(box).speed, 0)
        XCTAssertLessThan(try XCTUnwrap(box.presentation()).bounds.width, strip.minX)
        XCTAssertEqual(stripDarkness(in: window, area: strip), settled, accuracy: settled / 20,
                       "resuming keeps the finished word visible past the edge")
        held.stopAnimation(false)
        held.finishAnimation(at: .end)
        CATransaction.flush()
        XCTAssertEqual(stripDarkness(in: window, area: strip), settled, accuracy: settled / 20,
                       "the wide word stays visible when the widening ends")
    }

    private func stripDarkness(in window: UIWindow, area: CGRect) -> Int {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.preferredRange = .standard
        let image = UIGraphicsImageRenderer(bounds: area, format: format).image { _ in
            XCTAssertTrue(window.drawHierarchy(in: window.bounds, afterScreenUpdates: true))
        }
        let bytes = CapturePixels.bytes(image.cgImage)
        XCTAssertFalse(bytes.isEmpty)
        return stride(from: 0, to: bytes.count, by: 4).reduce(0) { $0 + 255 - Int(bytes[$1]) }
    }

    private func geometry(_ width: Double, height: Double = 200, left: Double = 16, top: Double = 0) -> [[String: Any]] {
        [["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": width + 32, "h": height + top],
         ["op": "fieldContent", "id": 2, "rect": [left, top, width, height]]]
    }

    private func spring(_ p: Presenter, _ ops: [[String: Any]]) {
        UIView.animate(springDuration: 0.5, bounce: 0) { p.apply(wireBatch(ops)) }
    }

    private func resize(_ box: CALayer, file: StaticString = #filePath, line: UInt = #line) throws -> CAPropertyAnimation {
        CATransaction.flush()
        let animation = try XCTUnwrap(box.animation(forKey: "bounds.size") as? CAPropertyAnimation, "UIKit's resize", file: file, line: line)
        XCTAssertTrue(animation.isAdditive, file: file, line: line)
        if animation.speed != 0 { XCTAssertNotEqual(animation.beginTime, 0, file: file, line: line) }
        return animation
    }

    /// The viewport's clock, which every layer in it keeps, stopped at `time`.
    private func stop(_ p: Presenter, at time: CFTimeInterval = CACurrentMediaTime()) {
        p.viewport.layer.speed = 0
        p.viewport.layer.timeOffset = time
        CATransaction.flush()
    }

    private func assertImmediate(_ node: NodeView, exceptRoll: Bool = false, file: StaticString = #filePath, line: UInt = #line) {
        let ink = node.textRasterLayer, box = node.textBoxLayer, lines = box?.lines
        XCTAssertNotNil(ink, file: file, line: line)
        for layer in [ink, ink?.textCast].compactMap({ $0 }) {
            for key in layer.animationKeys() ?? [] {
                let roll = key == kCATransition && (layer.animation(forKey: key) as? CATransition)?.type == .push
                XCTAssertTrue(exceptRoll && roll, "unexpected ink or cast animation \(key)", file: file, line: line)
            }
        }
        if let box, let lines {
            for key in lines.animationKeys() ?? [] {
                let clip = lines.animation(forKey: key) as? CAPropertyAnimation
                let resize = box.animation(forKey: key) as? CAPropertyAnimation
                XCTAssertTrue(clip?.keyPath == "bounds.size" && clip?.isAdditive == true
                    && resize?.keyPath == "bounds.size" && resize?.isAdditive == true,
                    "unexpected clip animation \(key)", file: file, line: line)
            }
        }
        XCTAssertNil(box?.inks?.animation(forKey: kCATransition), "unexpected fade", file: file, line: line)
        for layer in [node.layer, box, lines, box?.inks, ink, ink?.textCast].compactMap({ $0 }) {
            XCTAssertEqual(layer.speed, 1, file: file, line: line)
            XCTAssertEqual(layer.beginTime, 0, file: file, line: line)
            XCTAssertEqual(layer.timeOffset, 0, file: file, line: line)
        }
    }

    /// Compare the two presentation layers using the fixture's expected outsets.
    @discardableResult
    private func assertClip(_ node: NodeView, left: CGFloat = 0, right: CGFloat = 0, bottom: CGFloat = 0,
                            clipped: Bool = true,
                            file: StaticString = #filePath, line: UInt = #line) throws -> CGRect {
        let box = try XCTUnwrap(node.textBoxLayer, file: file, line: line)
        let lines = try XCTUnwrap(box.lines, file: file, line: line)
        let shown = try XCTUnwrap(box.presentation(), file: file, line: line)
        let clip = try XCTUnwrap(lines.presentation(), file: file, line: line)
        let ink = try XCTUnwrap(node.textRasterLayer, file: file, line: line)
        XCTAssertFalse(shown.masksToBounds, file: file, line: line)
        XCTAssertEqual(clip.masksToBounds, clipped, file: file, line: line)
        XCTAssertEqual(clip.frame.minX, -left, accuracy: 0.02, file: file, line: line)
        XCTAssertLessThanOrEqual(clip.frame.minY, 0, file: file, line: line)
        XCTAssertLessThanOrEqual(clip.frame.minY, ink.frame.minY + 0.02, file: file, line: line)
        XCTAssertEqual(clip.frame.maxX, shown.bounds.width + right, accuracy: right == 0 ? 0.02 : 0.5, file: file, line: line)
        XCTAssertEqual(clip.frame.maxY, shown.bounds.height + bottom, accuracy: bottom == 0 ? 0.02 : 0.5, file: file, line: line)
        XCTAssertTrue(ink.superlayer === box.paintLayer, file: file, line: line)
        let pixels = try XCTUnwrap(ink.presentation(), file: file, line: line)
        let at = shown.convert(pixels.frame.origin, from: pixels.superlayer)
        XCTAssertEqual(at.x, ink.frame.minX, accuracy: 0.01, file: file, line: line)
        XCTAssertEqual(at.y, ink.frame.minY, accuracy: 0.01, file: file, line: line)
        return shown.frame
    }

    private func assertUnclipped(_ box: TextBoxLayer, file: StaticString = #filePath, line: UInt = #line) throws {
        let lines = try XCTUnwrap(box.lines, file: file, line: line)
        XCTAssertFalse(box.masksToBounds, file: file, line: line)
        XCTAssertFalse(lines.masksToBounds, file: file, line: line)
        XCTAssertTrue(lines.animationKeys()?.isEmpty ?? true, file: file, line: line)
        XCTAssertNil(box.inks?.animation(forKey: kCATransition), "no fade is left", file: file, line: line)
    }

    /// The raster's image is assigned to the ink that UIKit actually displays.
    private func assertDisplayedRaster(_ node: NodeView, file: StaticString = #filePath, line: UInt = #line) throws {
        let ink = try XCTUnwrap(node.textRasterLayer, file: file, line: line)
        switch try XCTUnwrap(node.textRaster, file: file, line: line) {
        case .pixels(let image):
            XCTAssertTrue((ink.contents as AnyObject?) === image, file: file, line: line)
        case .drawn(let drawing):
            let layer = try XCTUnwrap(ink as? CoverageLayer, file: file, line: line)
            let coverage = try XCTUnwrap(layer.coverage, file: file, line: line)
            XCTAssertTrue(coverage.drawing === drawing, file: file, line: line)
            layer.displayIfNeeded()
            XCTAssertNotNil(layer.contents, file: file, line: line)
        case .coverage(let coverage):
            let layer = try XCTUnwrap(ink as? CoverageLayer, file: file, line: line)
            XCTAssertTrue(layer.coverage === coverage, file: file, line: line)
            layer.displayIfNeeded()
            XCTAssertNotNil(layer.contents, file: file, line: line)
        }
    }

    /// A paragraph's newly wrapped words fade in during a timed or spring resize,
    /// in both directions and with either kind of ink.
    func testRewrappedLinesFadeInDuringSpringAndTimedResizes() throws {
        for timed in [false, true] {
            for widening in [true, false] {
                let from = widening ? 168.0 : 368.0, to = widening ? 368.0 : 168.0
                let height = widening ? 240.0 : 100.0
                let style: [String: Any] = timed ? ["text_color": ["cs": [["s": "srgb-linear", "v": [4.0, 4.0, 4.0, 1.0]]]]] : [:]
                let (p, node) = try paragraph("text-relaid", text: Self.fuji, style: style,
                                              width: from + 32, height: height, box: [16, 0, from, height])
                let before = try XCTUnwrap(node.textRaster)
                let oldHeight = try XCTUnwrap(node.textRasterLayer).frame.height
                stop(p)
                RegionTextExecutor.queue.isSuspended = true
                defer { RegionTextExecutor.queue.isSuspended = false }
                let change = {
                    // Invalidate the wrap before the old raster can adopt the expanded frame.
                    p.apply(wireBatch(Array(self.geometry(to, height: 240).reversed())))
                }
                if timed { UIView.animate(withDuration: 0.3, delay: 0, options: .curveEaseInOut, animations: change) }
                else { UIView.animate(springDuration: 0.5, bounce: 0, animations: change) }
                XCTAssertTrue(node.textRasterReady, "batch paint for \(from) → \(to), timed: \(timed)")
                XCTAssertFalse(node.textRaster?.object === before.object)
                let ink = try XCTUnwrap(node.textRasterLayer)
                XCTAssertEqual(ink is CoverageLayer, !timed)
                try assertDisplayedRaster(node)
                XCTAssertEqual(ink.frame.height < oldHeight, widening, "the lines wrap at the new width")
                XCTAssertEqual(node.textRasterKey?.box.width, CGFloat(to))

                let box = try XCTUnwrap(node.textBoxLayer)
                let animation = try resize(box)
                try assertFade(node, p, following: animation, from: from, to: to)
                for fraction in [0.0, 0.15, 0.5, 0.8] {
                    stop(p, at: animation.beginTime + fraction * animation.duration)
                    let shown = try assertClip(node, clipped: false)
                    XCTAssertEqual(try XCTUnwrap(ink.presentation()).frame, ink.frame, "the new ink is in place from the start")
                    if fraction == 0 { XCTAssertEqual(shown.width, from, accuracy: 0.5) }
                    if fraction == 0.15 {
                        XCTAssertGreaterThan(shown.width, min(from, to))
                        XCTAssertLessThan(shown.width, max(from, to))
                    }
                }
                box.removeAnimation(forKey: "bounds.size")
                CATransaction.flush()
                try assertUnclipped(box)
                XCTAssertFalse(try XCTUnwrap(box.lines?.presentation()).masksToBounds)
            }
        }
    }

    /// A delayed widening holds the old picture at the old width while it waits.
    func testDelayedResizeHoldsAtTheStartingWidth() throws {
        let (p, node) = try paragraph("text-relaid-delay", text: Self.fuji, width: 200, height: 200, box: [16, 0, 168, 200])
        let before = try XCTUnwrap(node.textRaster)
        stop(p)
        RegionTextExecutor.queue.isSuspended = true
        defer { RegionTextExecutor.queue.isSuspended = false }
        // Invalidate the wrap before the old raster can adopt the expanded frame.
        UIView.animate(withDuration: 0.3, delay: 0.4) { p.apply(wireBatch(Array(self.geometry(368).reversed()))) }
        XCTAssertTrue(node.textRasterReady, "the batch paints the new lines")
        let box = try XCTUnwrap(node.textBoxLayer)
        let animation = try resize(box)
        XCTAssertFalse(node.textRaster?.object === before.object, "the new paint is present during the delay")
        try assertDisplayedRaster(node)
        try assertFade(node, p, following: animation, from: 168, to: 368)
        stop(p, at: animation.beginTime - 0.1)
        XCTAssertEqual(try assertClip(node, clipped: false).width, 168, accuracy: 0.5)
        stop(p, at: animation.beginTime + animation.duration / 2)
        XCTAssertGreaterThan(try assertClip(node, clipped: false).width, 168)
    }

    /// A vibrant paragraph first painted inside an animation takes its
    /// box's place and size at once, as a new view does.
    func testAVibrantParagraphFirstPaintedInAnAnimationIsNotClipped() throws {
        let (p, _) = try paragraph("text-vibrant-first-paint", text: "Collections", box: [0, 0, 400, 40])
        UIView.animate(withDuration: 0.5) {
            p.apply(wireBatch([
                ["op": "create", "id": 3, "kind": "view", "props": ["backgroundMaterial": "ultra-thin"],
                 "style": ["overflow_x": "hidden", "overflow_y": "hidden"]],
                ["op": "create", "id": 4, "kind": "text", "props": ["text": "Vibrant words"],
                 "style": ["font_size": 20.0, "text_color": [0.0, 0.0, 0.0, 255.0], "system_colors": ["text_color": "-apple-system-label"]]],
                ["op": "children", "id": 3, "ids": [4]],
                ["op": "children", "id": 1, "ids": [2, 3]],
                ["op": "frame", "id": 3, "x": 0.0, "y": 100.0, "w": 400.0, "h": 100.0],
                ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 400.0, "h": 60.0],
                ["op": "fieldContent", "id": 4, "rect": [20.0, 10.0, 300.0, 40.0]],
            ]))
            p.paintVisibleText()
        }
        let node = try XCTUnwrap(p.views[4])
        XCTAssertTrue(node.textRasterReady, "painted inside the animation")
        XCTAssertNotNil(node.vibrancyView, "a system colour on a blur is vibrant")
        let box = try XCTUnwrap(node.textBoxLayer)
        XCTAssertEqual(box.bounds.size, CGSize(width: 300, height: 40))
        XCTAssertNil(box.animationKeys(), "the box does not travel from a place the paragraph never showed at")
        try assertUnclipped(box)
    }

    /// After a single widening finishes, overflow is visible again at rest.
    func testTheClipIsRemovedWhenAResizeFinishes() throws {
        let (p, node) = try paragraph("text-relaid-ends", text: Self.fuji, width: 200, height: 200, box: [16, 0, 168, 200])
        spring(p, [["op": "props", "id": 2, "set": ["text": "Wulingyuan"]]] + geometry(368))
        let box = try XCTUnwrap(node.textBoxLayer), lines = try XCTUnwrap(box.lines)
        _ = try resize(box)
        XCTAssertTrue(lines.masksToBounds)
        waitFor("UIKit's resize completes and its clip is removed") {
            box.animation(forKey: "bounds.size") == nil && !lines.masksToBounds
        }
        try assertUnclipped(box)
        p.apply(wireBatch(geometry(268)))
        p.textRasters.settleVisible([node])
        try assertUnclipped(box)
        assertImmediate(node)
    }

    /// Once the box's resize has ended, interrupting its remaining clip
    /// copy lets the paragraph show overflow again.
    func testAnInterruptedClipIsReleasedWhenTheBoxResizeIsGone() throws {
        let (p, node) = try paragraph("text-relaid-interrupted-end", text: "Mount Fuji", width: 200, height: 200, box: [16, 0, 168, 200])
        stop(p)
        UIView.animate(withDuration: 0.3) {
            p.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "Wulingyuan"]]] + self.geometry(368)))
        }
        let box = try XCTUnwrap(node.textBoxLayer), lines = try XCTUnwrap(box.lines)
        let animation = try resize(box)
        lines.speed = 0
        lines.timeOffset = animation.beginTime
        p.viewport.layer.timeOffset = 0
        p.viewport.layer.speed = 1
        CATransaction.flush()
        waitFor("the box resize finishes without the paused clip", cap: 5) { box.animation(forKey: "bounds.size") == nil }
        XCTAssertNotNil(lines.animation(forKey: "bounds.size"))
        XCTAssertTrue(lines.masksToBounds)
        lines.removeAnimation(forKey: "bounds.size")
        CATransaction.flush()
        waitFor("the interrupted copy releases the clip", cap: 5) { !lines.masksToBounds }
        try assertUnclipped(box)
    }

    /// A paragraph keeps clipping to its travelling box when Core
    /// Animation interrupts only the clip's copy.
    func testAnInterruptedClipIsMirroredAgainWhileTheBoxResizes() throws {
        let (p, node) = try paragraph("text-relaid-interrupted", text: "Mount Fuji", width: 200, height: 200, box: [16, 0, 168, 200])
        stop(p)
        spring(p, [["op": "props", "id": 2, "set": ["text": "Wulingyuan"]]] + geometry(368))
        let box = try XCTUnwrap(node.textBoxLayer), lines = try XCTUnwrap(box.lines)
        let animation = try resize(box)
        stop(p, at: animation.beginTime + animation.duration * 0.25)
        let before = try assertClip(node)
        let interrupted = try XCTUnwrap(lines.animation(forKey: "bounds.size"))
        lines.removeAnimation(forKey: "bounds.size")
        CATransaction.flush()
        waitFor("the interrupted clip is mirrored again", cap: 5) {
            guard let current = lines.animation(forKey: "bounds.size") else { return false }
            return current.delegate !== interrupted.delegate
        }
        XCTAssertNotNil(box.animation(forKey: "bounds.size"))
        XCTAssertEqual(try assertClip(node).width, before.width, accuracy: 0.02)
        stop(p, at: animation.beginTime + animation.duration * 0.5)
        XCTAssertGreaterThan(try assertClip(node).width, before.width)
    }

    /// A retained resize keeps clipping after it reaches its final size
    /// and releases the clip when the box drops the animation.
    func testAFinishedResizeKeepsItsClipWhileRetained() throws {
        let (p, node) = try paragraph("text-relaid-retained", text: "Mount Fuji", width: 200, height: 200, box: [16, 0, 168, 200])
        stop(p)
        spring(p, [["op": "props", "id": 2, "set": ["text": "Wulingyuan"]]] + geometry(368))
        let box = try XCTUnwrap(node.textBoxLayer), lines = try XCTUnwrap(box.lines)
        let animation = (try resize(box)).copy() as! CAPropertyAnimation
        animation.delegate = nil
        animation.isRemovedOnCompletion = false
        animation.fillMode = .forwards
        box.add(animation, forKey: "bounds.size")
        CATransaction.flush()
        let mirror = try XCTUnwrap(lines.animation(forKey: "bounds.size"))
        stop(p, at: animation.beginTime + animation.duration * 1.1)
        let ending = try XCTUnwrap(mirror.delegate)
        ending.animationDidStop?(mirror, finished: true)
        XCTAssertTrue(lines.animation(forKey: "bounds.size") === mirror)
        XCTAssertEqual(try assertClip(node).width, 368, accuracy: 0.02)
        box.removeAnimation(forKey: "bounds.size")
        try assertUnclipped(box)
    }

    /// UIKit replaces a paragraph's resize under the same animation key.
    /// The first copy's delayed stop leaves the second copy clipping.
    func testAReplacedResizeCannotRemoveTheLaterClip() throws {
        let (p, node) = try paragraph("text-relaid-replaced", text: "Mount Fuji", width: 200, height: 200, box: [16, 0, 168, 200])
        let animator = UIViewPropertyAnimator(duration: 1, curve: .easeInOut) {
            p.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "Wulingyuan"]]] + self.geometry(368)))
        }
        stop(p)
        animator.startAnimation()
        defer { if animator.state == .active { animator.stopAnimation(true) } }
        CATransaction.flush()
        let box = try XCTUnwrap(node.textBoxLayer), lines = try XCTUnwrap(box.lines)
        let old = try XCTUnwrap(lines.animation(forKey: "bounds.size"))
        let oldDelegate = try XCTUnwrap(old.delegate)
        animator.pauseAnimation()
        animator.fractionComplete = 0.4
        CATransaction.flush()
        let current = try XCTUnwrap(lines.animation(forKey: "bounds.size"))
        XCTAssertFalse(current.delegate === oldDelegate)
        for finished in [true, false] {
            oldDelegate.animationDidStop?(old, finished: finished)
            XCTAssertTrue(lines.animation(forKey: "bounds.size") === current)
        }
        CATransaction.flush()
        try assertClip(node)
    }

    /// A bouncy widening takes the clip past the paragraph's final width
    /// and brings it back with the box.
    func testTheClipTravelsPastTheFinalBoxInABouncyResize() throws {
        let (p, node) = try paragraph("text-relaid-bounce", text: Self.fuji, width: 200, height: 200, box: [16, 0, 168, 200])
        stop(p)
        UIView.animate(springDuration: 0.8, bounce: 0.6) {
            p.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "Wulingyuan"]]] + self.geometry(368)))
        }
        p.textRasters.settleVisible([node])
        let box = try XCTUnwrap(node.textBoxLayer), animation = try resize(box)
        var peak: CGFloat = 0
        for step in 0...19 {
            stop(p, at: animation.beginTime + animation.duration * Double(step) / 20)
            let shown = try assertClip(node)
            peak = max(peak, shown.width)
            if step == 19 { XCTAssertLessThan(abs(shown.width - 368), 2, "the box has come back") }
        }
        XCTAssertGreaterThan(peak, 388, "the box overshoots its final size")
    }

    /// A paragraph moves and widens while its indented first word stays in
    /// the padding at the travelling origin.
    func testResizeKeepsInkInThePaddingAndAtTheTravellingOrigin() throws {
        let (p, node) = try paragraph("text-relaid-indent", text: Self.fuji, style: ["text_indent": -80.0],
                                      width: 260, height: 200, box: [90, 0, 168, 200])
        stop(p)
        spring(p, geometry(368, left: 84, top: 20))
        p.textRasters.settleVisible([node])
        CATransaction.flush()
        let box = try XCTUnwrap(node.textBoxLayer), animation = try resize(box)
        let left = -((try XCTUnwrap(node.textRasterLayer)).frame.minX)
        XCTAssertGreaterThan(left, 70, "the first word reaches into the padding")
        XCTAssertNotNil(box.animation(forKey: "position"))
        stop(p, at: animation.beginTime + animation.duration * 0.15)
        let travelling = try assertClip(node, left: left, clipped: false)
        XCTAssertGreaterThan(travelling.minY, 0)
        XCTAssertLessThan(travelling.minY, box.frame.minY)
        box.removeAllAnimations()
        try assertUnclipped(box)
        XCTAssertLessThan(try words(node).minX, box.frame.minX - 70)
    }

    /// A narrowing clips its old lines at the travelling edge while workers
    /// wait. New lines and their deeper HDR cast take over together on arrival.
    func testAWorkerReplacesInkAndHDRCastTogether() throws {
        let hdr: [String: Any] = ["cs": [["s": "srgb-linear", "v": [4.0, 4.0, 4.0, 1.0]]], "c": [255.0, 255.0, 255.0, 255.0]]
        for duringResize in [true, false] {
            let text = Array(repeating: "MMMMMMMMMM", count: 6).joined(separator: " ")
            let (p, node) = try paragraph("text-relaid-worker", text: text,
                style: ["font_family": "Menlo", "line_height": "20px", "text_shadow": ["o": [3.0, 18.0], "b": 0.0, "c": hdr]],
                height: 80, box: [16, 0, 368, 80])
            let ink = try XCTUnwrap(node.textRasterLayer), cast = try XCTUnwrap(ink.textCast)
            let oldInk = try XCTUnwrap(ink.contents as AnyObject?), oldCast = try XCTUnwrap(cast.contents as AnyObject?)
            stop(p)
            RegionTextExecutor.queue.isSuspended = true
            defer { RegionTextExecutor.queue.isSuspended = false }
            spring(p, [["op": "fieldContent", "id": 2, "rect": [16.0, 0.0, 168.0, 80.0]]])
            _ = p.refreshVisibleText()
            XCTAssertGreaterThan(p.textRasters.inFlight, 0)
            let box = try XCTUnwrap(node.textBoxLayer), animation = try resize(box)
            XCTAssertGreaterThan(ink.frame.maxX, 168)
            for fraction in [0.0, 0.2, 0.6] {
                stop(p, at: animation.beginTime + animation.duration * fraction)
                XCTAssertTrue((ink.contents as AnyObject?) === oldInk)
                XCTAssertTrue((cast.contents as AnyObject?) === oldCast)
                let shown = try assertClip(node)
                XCTAssertEqual(shown.height, 80, accuracy: 0.02)
                if fraction == 0 { XCTAssertEqual(shown.width, 368, accuracy: 0.02) }
                if fraction == 0.6 { XCTAssertLessThan(shown.width, ink.frame.maxX) }
            }
            if !duringResize { box.removeAllAnimations() }
            RegionTextExecutor.queue.isSuspended = false
            waitFor("the worker publishes the narrow raster") { node.textRasterSettled }
            XCTAssertFalse((ink.contents as AnyObject?) === oldInk)
            XCTAssertFalse((cast.contents as AnyObject?) === oldCast)
            XCTAssertTrue(ink.textCast === cast)
            XCTAssertTrue(ink.superlayer === cast.superlayer)
            XCTAssertEqual(ink.frame, cast.frame)
            XCTAssertEqual(cast.frame.maxY, 136, accuracy: 0.02)
            if duringResize { try assertFade(node, p, following: animation, from: 368, to: 168) } else { assertImmediate(node) }
            CATransaction.flush()
            if duringResize { try assertClip(node, right: 5.33, bottom: 56, clipped: false) }
            else { try assertUnclipped(box) }
        }
    }

    /// An unbroken word already visible beyond a narrow paragraph stays
    /// visible as its box widens over it and the new raster arrives.
    func testWideningKeepsAnOverflowingWordVisible() throws {
        let (p, node) = try paragraph("text-relaid-wide-word", text: String(repeating: "M", count: 8),
                                      height: 80, box: [16, 0, 100, 80])
        let ink = try XCTUnwrap(node.textRasterLayer)
        XCTAssertEqual(ink.frame.maxX, 150.67, accuracy: 0.5)
        stop(p)
        spring(p, [["op": "fieldContent", "id": 2, "rect": [16.0, 0.0, 200.0, 80.0]]])
        p.textRasters.settleVisible([node])
        XCTAssertEqual(node.textRasterKey?.box.width, 200)
        let box = try XCTUnwrap(node.textBoxLayer), animation = try resize(box)
        for fraction in [0.0, 0.1, 0.3, 0.7] {
            stop(p, at: animation.beginTime + fraction * animation.duration)
            let shown = try assertClip(node, right: 35, clipped: false)
            if fraction == 0 { XCTAssertEqual(shown.width, 100, accuracy: 0.02) }
            XCTAssertGreaterThanOrEqual(try XCTUnwrap(box.lines?.presentation()).frame.maxX + 0.02, ink.frame.maxX)
        }
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "MMMM"]]]))
        p.textRasters.settleVisible([node])
        CATransaction.flush()
        XCTAssertLessThan(try XCTUnwrap(node.textRasterLayer).frame.maxX, 100)
        try assertClip(node)
    }

    /// An unbroken word that overflows a narrowing stays whole when the
    /// paragraph widens again before that first resize ends.
    func testASecondResizeKeepsAnOverflowingWordVisible() throws {
        let (p, node) = try paragraph("text-relaid-repeated-word", text: String(repeating: "M", count: 9),
                                      height: 80, box: [16, 0, 200, 80])
        stop(p)
        UIView.animate(withDuration: 1, delay: 0, options: .curveLinear) {
            p.apply(wireBatch([["op": "fieldContent", "id": 2, "rect": [16.0, 0.0, 100.0, 80.0]]]))
        }
        p.textRasters.settleVisible([node])
        let box = try XCTUnwrap(node.textBoxLayer), first = try resize(box)
        XCTAssertEqual(node.specs?.paintedSize.width, 100)
        let turn = first.beginTime + first.duration * 0.5
        stop(p, at: turn)
        XCTAssertEqual(try XCTUnwrap(box.presentation()).bounds.width, 150, accuracy: 0.02)
        let before = try XCTUnwrap(box.lines?.presentation()).frame.maxX
        XCTAssertEqual(before, 201.67, accuracy: 0.5)
        XCTAssertNotNil(box.animation(forKey: "bounds.size"))

        let duration = 2.0
        UIView.animate(withDuration: duration, delay: 0, options: .curveLinear) {
            p.apply(wireBatch([["op": "fieldContent", "id": 2, "rect": [16.0, 0.0, 200.0, 80.0]]]))
        }
        p.textRasters.settleVisible([node])
        _ = try resize(box)
        let ink = try XCTUnwrap(node.textRasterLayer)
        XCTAssertEqual(node.specs?.paintedSize.width, 200)
        XCTAssertEqual(ink.frame.maxX, 151.67, accuracy: 0.5)
        // The narrowing ends a quarter of the way through the widening and takes the box to 125 points.
        for (fraction, width) in [(0.0, 150.0), (0.1, 140.0), (0.25, 125.0), (0.3, 130.0), (0.7, 170.0)] {
            stop(p, at: turn + duration * fraction)
            XCTAssertEqual(try assertClip(node, right: 51.67, clipped: false).width, width, accuracy: 0.5)
            let edge = try XCTUnwrap(box.lines?.presentation()).frame.maxX
            if fraction == 0 { XCTAssertEqual(edge, before, accuracy: 0.5) }
            XCTAssertGreaterThanOrEqual(edge + 0.02, ink.frame.maxX)
        }
        let paused = CABasicAnimation(keyPath: "bounds.size")
        paused.isAdditive = true
        paused.fromValue = NSValue(cgSize: CGSize(width: -30, height: 0))
        paused.toValue = paused.fromValue
        paused.duration = 1
        paused.speed = 0
        paused.timeOffset = 0.5
        box.add(paused, forKey: "bounds.size")
        CATransaction.flush()
        try assertClip(node, right: 51.67, clipped: false)
    }

    /// A batch that changes a paragraph's width twice widens it from the
    /// width the last frame showed, and an overflowing word stays whole.
    func testTwoSizeChangesInOneBatchKeepAnOverflowingWordVisible() throws {
        let (p, node) = try paragraph("text-relaid-two-steps", text: String(repeating: "M", count: 9),
                                      height: 80, box: [16, 0, 100, 80])
        XCTAssertNil(node.textBoxLayer, "the first change makes the box")
        stop(p)
        spring(p, [["op": "fieldContent", "id": 2, "rect": [16.0, 0.0, 150.0, 80.0]],
                   ["op": "fieldContent", "id": 2, "rect": [16.0, 0.0, 200.0, 80.0]]])
        p.textRasters.settleVisible([node])
        XCTAssertEqual(node.specs?.paintedSize.width, 200)
        let box = try XCTUnwrap(node.textBoxLayer), animation = try resize(box)
        XCTAssertEqual(box.animationKeys()?.filter { $0.hasPrefix("bounds.size") }.count, 2)
        for fraction in [0.0, 0.3] {
            stop(p, at: animation.beginTime + fraction * animation.duration)
            let shown = try assertClip(node, right: 51.67, clipped: false)
            if fraction == 0 { XCTAssertEqual(shown.width, 100, accuracy: 0.02) }
        }
    }

    /// Lines visible below a fixed-height paragraph stay visible while its
    /// box grows down over them.
    func testGrowingKeepsOverflowingLinesVisible() throws {
        let text = Array(repeating: "MMMM", count: 5).joined(separator: "\n")
        let (p, node) = try paragraph("text-relaid-tall-lines", text: text,
            style: ["font_family": "Menlo", "white_space": "pre", "line_height": "20px"], height: 160, box: [16, 0, 200, 40])
        let ink = try XCTUnwrap(node.textRasterLayer)
        XCTAssertEqual(ink.frame.maxY, 102, accuracy: 0.5)
        stop(p)
        spring(p, [["op": "fieldContent", "id": 2, "rect": [16.0, 0.0, 200.0, 140.0]]])
        p.textRasters.settleVisible([node])
        XCTAssertEqual(node.textRasterKey?.box.height, 140)
        let box = try XCTUnwrap(node.textBoxLayer), animation = try resize(box)
        for fraction in [0.0, 0.1, 0.3, 0.7] {
            stop(p, at: animation.beginTime + fraction * animation.duration)
            let shown = try assertClip(node, bottom: 62, clipped: false)
            if fraction == 0 { XCTAssertEqual(shown.height, 40, accuracy: 0.02) }
            XCTAssertGreaterThanOrEqual(try XCTUnwrap(box.lines?.presentation()).frame.maxY + 0.02, ink.frame.maxY)
        }
    }

    /// A transparent text shadow with a long offset leaves the clip right
    /// at the travelling edge.
    func testATransparentShadowAddsNoReachToTheClip() throws {
        let (p, node) = try paragraph("text-relaid-clear-shadow", text: "Ink",
            style: ["text_shadow": ["o": [200.0, 0.0], "b": 0.0, "c": [0.0, 0.0, 0.0, 0.0]]], height: 80, box: [16, 0, 100, 80])
        let ink = try XCTUnwrap(node.textRasterLayer)
        XCTAssertEqual(ink.shadowColor?.alpha, 0)
        XCTAssertEqual(ink.shadowOffset.width, 200)
        stop(p)
        spring(p, [["op": "fieldContent", "id": 2, "rect": [16.0, 0.0, 180.0, 80.0]]])
        p.textRasters.settleVisible([node])
        let box = try XCTUnwrap(node.textBoxLayer), animation = try resize(box)
        stop(p, at: animation.beginTime + animation.duration * 0.2)
        try assertClip(node, clipped: false)
    }

    /// The clip encloses the offset and blurred cast of a paragraph's SDR
    /// text shadow while the paragraph widens.
    func testAShadowCastByCoreAnimationAddsReachToTheClip() throws {
        let (p, node) = try paragraph("text-relaid-sdr-shadow", text: "MMMM",
            style: ["font_family": "Menlo", "text_shadow": ["o": [90.0, 0.0], "b": 8.0, "c": [0.0, 0.0, 0.0, 255.0]]],
            height: 80, box: [16, 0, 100, 80])
        let ink = try XCTUnwrap(node.textRasterLayer)
        XCTAssertEqual(ink.shadowRadius, 4)
        XCTAssertEqual(ink.shadowOffset.width, 90)
        XCTAssertNil(ink.textCast)
        stop(p)
        spring(p, [["op": "fieldContent", "id": 2, "rect": [16.0, 0.0, 120.0, 80.0]]])
        p.textRasters.settleVisible([node])
        let box = try XCTUnwrap(node.textBoxLayer), animation = try resize(box)
        for fraction in [0.0, 0.2, 0.6] {
            stop(p, at: animation.beginTime + fraction * animation.duration)
            try assertClip(node, right: 70.33, clipped: false)
            XCTAssertEqual(try XCTUnwrap(box.lines?.presentation()).frame.minY, -13.33, accuracy: 0.5)
        }
    }

    /// A paragraph's resize follows a scrubbed gesture, continues forward, then
    /// plays back to its starting width with the clip following each frame.
    func testTheClipFollowsAPropertyAnimatorThroughScrubbingAndReversal() throws {
        let (p, node) = try paragraph("text-relaid-gesture", text: "Mount Fuji", width: 200, height: 200, box: [16, 0, 168, 200])
        let animator = UIViewPropertyAnimator(duration: 1, curve: .easeInOut) {
            p.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "Wulingyuan"]]] + self.geometry(368)))
        }
        stop(p)
        animator.startAnimation()
        defer { if animator.state == .active { animator.stopAnimation(true) } }
        CATransaction.flush()
        let box = try XCTUnwrap(node.textBoxLayer)
        animator.pauseAnimation()
        var widths: [CGFloat] = []
        for fraction in [0.25, 0.7, 0.4] {
            animator.fractionComplete = fraction
            CATransaction.flush()
            XCTAssertEqual(try resize(box).speed, 0)
            widths.append(try assertClip(node).width)
        }
        XCTAssertGreaterThan(widths[1], widths[0])
        XCTAssertLessThan(widths[2], widths[1])
        animator.continueAnimation(withTimingParameters: nil, durationFactor: 1)
        CATransaction.flush()
        let forward = try resize(box)
        XCTAssertGreaterThan(forward.speed, 0)
        var width = widths[2]
        for fraction in [0.5, 0.6] {
            stop(p, during: forward, at: fraction)
            let next = try assertClip(node).width
            XCTAssertGreaterThan(next, width)
            width = next
        }
        animator.pauseAnimation()
        animator.fractionComplete = 0.6
        animator.isReversed = true
        animator.continueAnimation(withTimingParameters: nil, durationFactor: 1)
        CATransaction.flush()
        let reverse = try resize(box)
        XCTAssertLessThan(reverse.speed, 0)
        let reverseStart = p.viewport.layer.timeOffset
        stop(p, at: reverseStart + 0.1)
        width = try assertClip(node).width
        XCTAssertGreaterThan(width, 200)
        var previous = width
        for step in 3...40 {
            stop(p, at: reverseStart + Double(step) * 0.05)
            let next = try assertClip(node).width
            XCTAssertLessThanOrEqual(next, previous + 0.02)
            previous = next
            if next <= 169 { break }
        }
        XCTAssertEqual(previous, 168, accuracy: 1)
        animator.stopAnimation(false)
        animator.finishAnimation(at: .start)
        XCTAssertNil(box.animation(forKey: "bounds.size"))
        try assertUnclipped(box)
        assertImmediate(node)
    }

    /// A timed resize shares its clock and curve with the fade. A spring
    /// finishes fading before the box settles.
    private func assertFade(_ node: NodeView, _ p: Presenter, following resize: CAPropertyAnimation, from: CGFloat, to: CGFloat,
                            file: StaticString = #filePath, line: UInt = #line) throws {
        let box = try XCTUnwrap(node.textBoxLayer, file: file, line: line)
        let ink = try XCTUnwrap(node.textRasterLayer, file: file, line: line)
        let transition = sequence(first: ink, next: \.superlayer).prefix { $0 !== node.layer }.lazy
            .compactMap { $0.animation(forKey: kCATransition) }.first
        let fade = try XCTUnwrap(transition as? CATransition, "the fade", file: file, line: line)
        XCTAssertEqual(fade.type, .fade, file: file, line: line)
        if resize is CASpringAnimation {
            XCTAssertLessThan(fade.duration, resize.duration, file: file, line: line)
            return
        }
        XCTAssertEqual(fade.beginTime, resize.beginTime, file: file, line: line)
        XCTAssertEqual(fade.duration, resize.duration, file: file, line: line)
        XCTAssertEqual(fade.speed, resize.speed, file: file, line: line)
        XCTAssertEqual(fade.timeOffset, resize.timeOffset, file: file, line: line)
        XCTAssertEqual(fade.fillMode, .backwards, file: file, line: line)
        let curve = try XCTUnwrap(fade.timingFunction, file: file, line: line)
        let stopped = (p.viewport.layer.speed, p.viewport.layer.timeOffset)
        defer { (p.viewport.layer.speed, p.viewport.layer.timeOffset) = stopped }
        for fraction in [0.05, 0.1, 0.2, 0.3, 0.5, 0.7] {
            stop(p, at: resize.beginTime + fraction * resize.duration)
            let width = try XCTUnwrap(box.presentation(), file: file, line: line).bounds.width
            XCTAssertEqual(Self.progress(of: curve, at: fraction), Double((width - from) / (to - from)), accuracy: 0.04,
                           "the fade is as far along as the box at \(fraction) of the resize", file: file, line: line)
        }
    }

    /// A timing curve's progress at `x`, its fraction of the duration.
    private static func progress(of curve: CAMediaTimingFunction, at x: Double) -> Double {
        var first = [Float](repeating: 0, count: 2), second = [Float](repeating: 0, count: 2)
        curve.getControlPoint(at: 1, values: &first)
        curve.getControlPoint(at: 2, values: &second)
        let (x1, y1, x2, y2) = (Double(first[0]), Double(first[1]), Double(second[0]), Double(second[1]))
        var low = 0.0, high = 1.0
        for _ in 0..<40 {
            let t = (low + high) / 2, u = 1 - t
            if 3 * u * u * t * x1 + 3 * u * t * t * x2 + t * t * t < x { low = t } else { high = t }
        }
        let t = (low + high) / 2, u = 1 - t
        return 3 * u * u * t * y1 + 3 * u * t * t * y2 + t * t * t
    }

    /// Seek to an animation's local progress on the stopped viewport clock.
    private func stop(_ p: Presenter, during animation: CAAnimation, at fraction: Double) {
        let elapsed = (animation.duration * fraction - animation.timeOffset) / Double(animation.speed)
        stop(p, at: animation.beginTime + elapsed)
    }

    /// A fitting scale painted during a resize fades in. A replacement
    /// sentence shows in the frame that starts the
    /// paragraph's resize.
    func testFittedWordsFadeAndReplacementWordsShowAtOnceInAResize() throws {
        let (p, node) = try paragraph("text-relaid-fit", text: Self.fuji, height: 200, box: [16, 0, 368, 200])
        stop(p)
        let original = try XCTUnwrap(node.textRaster)
        spring(p, [["op": "props", "id": 2, "set": ["fitScale": "0.8"]]] + geometry(268))
        p.textRasters.settleVisible([node])
        XCTAssertFalse(node.textRaster?.object === original.object)
        XCTAssertEqual(node.textRasterSpec?.runs.first?.size, 16)
        CATransaction.flush()
        try assertClip(node, clipped: false)
        let box = try XCTUnwrap(node.textBoxLayer)
        try assertFade(node, p, following: try resize(box), from: 368, to: 268)
        let other = "Mount Fuji is an active volcano. Its last eruption was in 1707."
        spring(p, [["op": "props", "id": 2, "set": ["text": other]]] + geometry(368))
        XCTAssertEqual(node.textRasterSpec?.runs.map(\.text).joined(), other, "other words are painted in the resize batch")
        CATransaction.flush()
        try assertClip(node)
        assertImmediate(node)
    }

    /// A box reset for its next row carries no fade into it.
    func testAResetBoxEndsItsFade() throws {
        let (p, node) = try paragraph("text-relaid-reset", text: Self.fuji, height: 200, box: [16, 0, 368, 200])
        stop(p)
        spring(p, [["op": "props", "id": 2, "set": ["fitScale": "0.8"]]] + geometry(268))
        p.textRasters.settleVisible([node])
        let box = try XCTUnwrap(node.textBoxLayer)
        try assertFade(node, p, following: try resize(box), from: 368, to: 268)
        box.reset()
        try assertUnclipped(box)
        assertImmediate(node)
    }

    /// The resize affects only the clip's geometry, so the ink and cast keep
    /// their numeral transition on the ordinary layer clock.
    func testANumeralRollKeepsRunningDuringAResize() throws {
        try XCTSkipIf(UIAccessibility.isReduceMotionEnabled, "Reduce Motion: nothing rolls")
        let hdr: [String: Any] = ["cs": [["s": "srgb-linear", "v": [4.0, 4.0, 4.0, 1.0]]], "c": [255.0, 255.0, 255.0, 255.0]]
        let (p, node) = try paragraph("text-relaid-roll", text: "41 landmarks",
            style: ["content_transition": "numeric", "text_shadow": ["o": [3.0, 3.0], "b": 0.0, "c": hdr]], box: [16, 0, 368, 40])
        stop(p)
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "42 landmarks"]]]))
        p.textRasters.settleVisible([node])
        let ink = try XCTUnwrap(node.textRasterLayer), cast = try XCTUnwrap(ink.textCast)
        let roll = try XCTUnwrap(ink.animation(forKey: kCATransition) as? CATransition)
        let castRoll = try XCTUnwrap(cast.animation(forKey: kCATransition) as? CATransition)
        XCTAssertEqual(roll.type, .push)
        XCTAssertEqual(castRoll.type, .push)
        spring(p, [["op": "fieldContent", "id": 2, "rect": [16.0, 0.0, 268.0, 40.0]]])
        p.textRasters.settleVisible([node])
        CATransaction.flush()
        try assertClip(node)
        XCTAssertTrue(ink.animation(forKey: kCATransition) === roll)
        XCTAssertTrue(cast.animation(forKey: kCATransition) === castRoll)
        assertImmediate(node, exceptRoll: true)
    }

    func testARollEndsWhenItsParagraphStopsRolling() throws {
        try XCTSkipIf(UIAccessibility.isReduceMotionEnabled, "Reduce Motion: nothing rolls")
        let (p, node) = try paragraph("text-roll-ends", text: "41 landmarks", style: ["content_transition": "numeric"], box: [16, 0, 368, 40])
        stop(p)
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "42 landmarks"]]]))
        p.textRasters.settleVisible([node])
        let ink = try XCTUnwrap(node.textRasterLayer)
        XCTAssertNotNil(ink.animation(forKey: kCATransition))
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["font_size": 20.0]], ["op": "props", "id": 2, "set": ["text": "43 landmarks"]]]))
        p.textRasters.settleVisible([node])
        XCTAssertTrue(node.textRasterLayer === ink)
        XCTAssertNil(ink.animation(forKey: kCATransition))
    }
}
#endif
