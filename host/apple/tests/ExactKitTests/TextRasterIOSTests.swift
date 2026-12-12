#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactImages
import ExactMarkdown

/// Paragraph pixels come from worker jobs the pump admits ahead of the list's
/// travel. What shows gets pixels before the frame commits, from its job if a
/// worker began it, else painted then; a job for what the list has carried
/// past at speed is dropped. UIKit, so a simulator runs it:
///   bun host/apple/build.mjs --test --ios
final class TextRasterIOSTests: XCTestCase {
    private var window: UIWindow!

    func fixture(_ label: String) -> ExactSession {
        let session = ExactApp.shared.makeSession(label: label)
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        // The data activation that follows a session's first draw lands an
        // empty batch at a turn no test chooses, and a batch in a new text
        // namespace draws every paragraph again: these tests have no data.
        session.activatedGeneration = session.generation
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text",
             "props": ["text": "Why a magazine measures first and draws second"], "style": ["font_size": 16.0]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 2000.0],
            // Below the 400 pt scrollport, inside the lead.
            ["op": "frame", "id": 2, "x": 0.0, "y": 500.0, "w": 300.0, "h": 40.0],
        ]))
        // First display asks for pixels too; let that settle, then take them
        // away, and the kept ones that would show them again, so what follows
        // is the pump's alone.
        window.layoutIfNeeded(); p.viewport.layer.displayIfNeeded()
        p.views[2]?.layer.displayIfNeeded()
        drain(p)
        p.views[2]?.dropTextRaster()
        p.textRasters.dropKept()
        // Each test drives the rasterizer; completions cannot refill it.
        p.scrollPump.reset()
        p.textRasters.slotFreed = nil
        return session
    }
    /// Where the list's scroll carries it: the view moves, nothing redraws.
    func move(_ p: Presenter, y: CGFloat) { p.views[2]?.frame.origin.y = y }
    /// Let the suspended worker queue run and its mailboxes publish.
    func drain(_ p: Presenter) {
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        let end = Date().addingTimeInterval(2)
        while p.textRasters.inFlight > 0 && Date() < end { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
    }

    func testAlignedExtentsKeepTheirPhysicalPixelSpan() {
        let bounds = CGRect(x: 0, y: 0, width: 402, height: 874)
        func extent(_ physical: CGRect, scale: CGFloat = 3, clip: CGRect? = nil) -> TextRasterExtent {
            TextRasterJob.alignedExtent(
                CGRect(x: physical.minX / scale, y: physical.minY / scale,
                       width: physical.width / scale, height: physical.height / scale),
                bounds: bounds, clip: clip, scale: scale)
        }

        let hero = extent(CGRect(x: -2, y: -6, width: 787, height: 274))
        XCTAssertEqual(hero.rect.minX, -2 / 3, accuracy: 1e-12)
        XCTAssertEqual(hero.rect.width, 787 / 3, accuracy: 1e-12)
        XCTAssertEqual(hero.rect.height, 274 / 3, accuracy: 1e-12)
        XCTAssertEqual(hero.pixels, CGSize(width: 787, height: 274),
                       "787 physical pixels allocate 787, not 788")

        XCTAssertEqual(extent(CGRect(x: 1, y: 3, width: 781, height: 5)).pixels,
                       CGSize(width: 781, height: 5), "positive thirds retain their edge span")
        XCTAssertEqual(extent(CGRect(x: -700, y: 0, width: 600, height: 5)).pixels,
                       CGSize(width: 600, height: 5), "negative overflow retains its edge span")
        XCTAssertEqual(extent(CGRect(x: -700, y: 0, width: 781, height: 5)).pixels,
                       CGSize(width: 781, height: 5), "an extent crossing zero retains its edge span")
        XCTAssertEqual(extent(CGRect(x: 1, y: 3, width: 782, height: 5)).pixels,
                       CGSize(width: 782, height: 5), "adjacent positive thirds retain their edge span")

        for scale: CGFloat in [1, 2] {
            let ordinary = extent(CGRect(x: -7, y: -5, width: 263, height: 91), scale: scale)
            XCTAssertEqual(ordinary.pixels, CGSize(width: 263, height: 91), "\(scale)x")
        }

        let clipped = TextRasterJob.alignedExtent(
            CGRect(x: -20, y: -20, width: 300, height: 160), bounds: bounds,
            clip: CGRect(x: CGFloat(1) / 3, y: CGFloat(2) / 3,
                         width: CGFloat(781) / 3, height: CGFloat(274) / 3), scale: 3)
        XCTAssertEqual(clipped.pixels, CGSize(width: 781, height: 274))
        XCTAssertEqual(clipped.rect.minX, 1 / 3, accuracy: 1e-12)

        let unaligned = CGRect(x: 0.2, y: 0.1, width: 1, height: 1.1)
        let unchanged = TextRasterJob.alignedExtent(unaligned, bounds: unaligned, clip: nil, scale: 3)
        XCTAssertEqual(unchanged.rect, unaligned)
        XCTAssertNil(unchanged.pixels, "an unchanged layout box keeps width-only allocation")
        XCTAssertEqual((unchanged.rect.width * 3).rounded(.up), 3)
    }

    func testCroppedRenderAllocatesOnePixelPerAlignedPhysicalPixel() throws {
        let engine = TextEngine(resolve: { _ in nil })
        let run = Run(text: "Finder Apple Health", size: 40, weight: 900, family: 0,
                      italic: true, lineHeight: 44, letterSpacing: -0.5)
        let spec = Spec(runs: [run], align: 0, lineClamp: 0, color: [255, 255, 255, 255])
        let paragraph = engine.paragraph(spec, width: 360)
        let geometry = try XCTUnwrap(engine.measuredBreaks(spec, width: 360))
        let box = CGRect(x: 0, y: 0, width: 360, height: paragraph.height)
        let job = TextRasterJob(source: engine.attributed(spec), ranges: geometry.ranges,
                                baselines: geometry.baselines, flush: 0, box: box,
                                size: box.size, scale: 3, crop: true)
        let raster = try XCTUnwrap(job.render(lines: paragraph.lines))
        XCTAssertNotEqual(raster.frame, box, "crop exercises the aligned-ink path")
        XCTAssertEqual(raster.frame.minX * 3, (raster.frame.minX * 3).rounded(), accuracy: 1e-9)
        XCTAssertEqual(raster.frame.minY * 3, (raster.frame.minY * 3).rounded(), accuracy: 1e-9)
        let pixels = try XCTUnwrap(raster.pixels)
        XCTAssertEqual(pixels.width, Int((raster.frame.width * 3).rounded()))
        XCTAssertEqual(pixels.height, Int((raster.frame.height * 3).rounded()))
        XCTAssertTrue(raster.covered.contains(raster.frame), "crop keeps the larger covered region")
    }

    func testAParagraphThatShowsBeforeItsWorkerBeganIsPaintedBeforeTheCommit() throws {
        let session = fixture("text-visible-paint")
        defer { session.destroy(); RegionTextExecutor.queue.isSuspended = false }
        let p = session.presenter
        let node = try XCTUnwrap(p.views[2])
        XCTAssertFalse(p.textIsVisible(node))
        RegionTextExecutor.queue.isSuspended = true
        p.refreshVisibleText()
        XCTAssertEqual(p.textRasters.inFlight, 1, "the lead paragraph has a worker job")
        XCTAssertFalse(node.textRasterReady)

        // The list scrolls it in; no worker has begun its job.
        move(p, y: 100)
        XCTAssertTrue(p.textIsVisible(node))
        p.paintVisibleText()
        XCTAssertTrue(node.textRasterReady, "what shows has pixels before the frame commits")
        XCTAssertNotNil(node.textRaster)

        drain(p)
        XCTAssertEqual(p.textRasters.inFlight, 0)
        XCTAssertFalse(node.textRasterFailed, "the dropped job is not a failure")
        XCTAssertTrue(node.textRasterSettled)
    }

    /// A kept raster counts its key's text too: a long paragraph clamped to one line, whose drawing is
    /// small, is past an entry's allowance and is not kept, so showing it again takes a worker; a short
    /// one is kept and shows again at once
    func testAKeptRasterCountsItsTextSoALongClampedParagraphIsNotKept() throws {
        let session = ExactApp.shared.makeSession(label: "text-kept-long")
        defer { session.destroy(); RegionTextExecutor.queue.isSuspended = false }
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        let long = String(repeating: "Why a magazine measures first. ", count: 2400)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "A short paragraph"], "style": ["font_size": 16.0, "line_clamp": 1]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": long], "style": ["font_size": 16.0, "line_clamp": 1]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 2000.0],
            // Below the 400 pt scrollport, inside the lead.
            ["op": "frame", "id": 2, "x": 0.0, "y": 500.0, "w": 300.0, "h": 24.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 540.0, "w": 300.0, "h": 24.0],
        ]))
        let short = try XCTUnwrap(p.views[2]), clamped = try XCTUnwrap(p.views[3])
        XCTAssertGreaterThan(long.utf8.count, 64 * 1024, "past an entry's allowance")
        p.refreshVisibleText()
        drain(p)
        XCTAssertTrue(short.textRasterReady && clamped.textRasterReady, "both painted once")
        short.dropTextRaster(); clamped.dropTextRaster()
        RegionTextExecutor.queue.isSuspended = true
        p.refreshVisibleText()
        XCTAssertTrue(short.textRasterReady, "the short paragraph's is kept and shows again")
        XCTAssertFalse(clamped.textRasterReady, "the long one's is not kept")
        XCTAssertEqual(p.textRasters.inFlight, 1, "a worker paints it again")
    }

    func testAJobForAParagraphTheListCarriedPastAtSpeedIsDroppedAndOwedAgain() throws {
        let session = fixture("text-passed")
        defer { session.destroy(); RegionTextExecutor.queue.isSuspended = false }
        let p = session.presenter
        let node = try XCTUnwrap(p.views[2])
        RegionTextExecutor.queue.isSuspended = true
        p.refreshVisibleText()
        XCTAssertEqual(p.textRasters.inFlight, 1)

        // Travelling down at 5,000 pt/s, the list has carried it above the port.
        move(p, y: -200)
        p.refreshVisibleText(velocity: 5000)
        XCTAssertNil(node.textRasterKey, "a dropped job leaves the paragraph owing one")
        drain(p)
        XCTAssertEqual(p.textRasters.inFlight, 0)
        XCTAssertNil(node.textRaster, "no worker painted the passed paragraph")
        XCTAssertFalse(node.textRasterFailed)

        // The list turns back: it is ahead of the travel again and gets a job.
        move(p, y: 500)
        RegionTextExecutor.queue.isSuspended = true
        p.refreshVisibleText(velocity: 5000)
        XCTAssertEqual(p.textRasters.inFlight, 1)
    }

    /// A paragraph taller than 4,096 pt paints a band around the port. A
    /// worker paints one that leads the port's travel; the port keeps it
    /// until it comes within half a port of its edge ahead, and then a worker
    /// paints the next. A paragraph that shows without pixels is painted here.
    /// An 800 pt port: at 3x only the worker's budget holds two of them.
    func testATallParagraphsBandsArePaintedAheadOfThePort() throws {
        let session = ExactApp.shared.makeSession(label: "text-bands")
        defer { session.destroy(); RegionTextExecutor.queue.isSuspended = false }
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 800, height: 800))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        let words = Array(repeating: "Why a magazine measures first and draws second.", count: 600).joined(separator: " ")
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": words], "style": ["font_size": 16.0]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 800.0, "h": 6000.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 800.0, "h": 6000.0],
        ]))
        window.layoutIfNeeded()
        func scroll(_ y: CGFloat) { p.viewport.contentOffset.y = y }
        // Mid-paragraph, where no edge clamps the band. A scroll paints what
        // shows at once: let that settle, then take the pixels away.
        scroll(2000)
        drain(p)
        let node = try XCTUnwrap(p.views[2])
        node.dropTextRaster()
        RegionTextExecutor.queue.isSuspended = true
        p.textRasters.ensure(node, urgent: false)
        XCTAssertEqual(p.textRasters.inFlight, 1, "a worker paints the band")
        let first = try XCTUnwrap(node.textRasterKey?.clip)
        let port = p.textPreparationRect(node)
        XCTAssertTrue(first.contains(port))
        XCTAssertGreaterThan(first.maxY - port.maxY, port.minY - first.minY, "with more of it ahead of the travel than behind")
        drain(p)
        XCTAssertTrue(node.textRasterReady)

        scroll(2050)
        XCTAssertTrue(p.textRasters.ensure(node, urgent: false))
        XCTAssertEqual(node.textRasterKey?.clip, first, "well inside the band, the port keeps it")
        XCTAssertEqual(p.textRasters.inFlight, 0)

        scroll(first.maxY - 150 - port.height)
        RegionTextExecutor.queue.isSuspended = true
        p.textRasters.ensure(node, urgent: false)
        let next = try XCTUnwrap(node.textRasterKey?.clip)
        XCTAssertEqual(p.textRasters.inFlight, 1, "within half a port of its edge, a worker paints the next")
        XCTAssertGreaterThan(next.maxY, first.maxY)
        drain(p)

        scroll(4000)
        RegionTextExecutor.queue.isSuspended = true
        node.dropTextRaster()
        p.textRasters.ensure(node, urgent: true)
        XCTAssertTrue(node.textRasterReady, "shown without pixels: painted here, the queue held")
        XCTAssertTrue(try XCTUnwrap(node.textRasterKey?.clip).contains(p.textPreparationRect(node)))
    }

    /// A band's job lays out only the lines that can paint in it, and paints
    /// what a job of all the paragraph's lines paints there. Every band down a
    /// long Markdown document, urgent and led, is compared pixel for pixel. A
    /// band's bitmap may be narrower: it holds only its own lines' ink.
    func testABandsJobPaintsItsOwnLinesAsAllTheLinesDo() throws {
        // Installed, the Markdown expands into lines of three sizes (headings,
        // prose, code), which a band's reach must cover
        let installed = MarkdownLink.installed
        ExactMarkdown.install()
        let session = ExactApp.shared.makeSession(label: "text-band-lines")
        defer { session.destroy(); RegionTextExecutor.queue.isSuspended = false; MarkdownLink.installed = installed }
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 800, height: 600))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        let section = (1...30).map { i in
            "## \(i). Why a magazine measures first\n\nIt measures first and draws second, so a column " +
            "knows its height before a single glyph is set. " + String(repeating: "Reflow keeps every line. ", count: i % 7 + 3) +
            "\n\n- one item\n- another item, a little longer\n\n```\nlet line = \(i) // a code line wider than most of the prose around it\n```\n\n> A quote."
        }.joined(separator: "\n\n")
        func frames(_ height: Double) -> [[String: Any]] { [
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 800.0, "h": height + 32],
            ["op": "frame", "id": 2, "x": 16.0, "y": 16.0, "w": 700.0, "h": height],
        ] }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": section, "markup": "markdown"], "style": ["font_size": 17.0, "line_height": "26px"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
        ] + frames(40000)))
        let node = try XCTUnwrap(p.views[2]), engine = try XCTUnwrap(node.text)
        let layout = try XCTUnwrap(node.paragraphLayout())
        XCTAssertFalse(try XCTUnwrap(layout.shape).attributed.string.contains("## "), "the Markdown is expanded")
        p.apply(wireBatch(frames(Double(ceil((layout.baselines.last ?? 0) + 26)))))
        window.layoutIfNeeded()
        let maxY = p.viewport.contentSize.height - p.viewport.bounds.height
        XCTAssertGreaterThan(maxY, 3000, "a document many ports tall")
        var bands = 0
        for y in stride(from: CGFloat(0), through: maxY, by: 431) {
            p.viewport.contentOffset.y = y
            drain(p)
            for urgent in [true, false] {
                node.dropTextRaster()
                RegionTextExecutor.queue.isSuspended = true
                p.textRasters.ensure(node, urgent: urgent)
                let key = try XCTUnwrap(node.textRasterKey)
                let clip = try XCTUnwrap(key.clip, "the document is painted in bands")
                let own = try XCTUnwrap(p.textRasters.job(node, key: key, engine: engine))
                let geometry = try XCTUnwrap(engine.measuredBreaks(key.spec, width: key.box.width) ?? node.paragraphLayout().map(LineGeometry.init))
                let all = TextRasterJob(source: own.source, ranges: geometry.ranges, baselines: geometry.baselines, flush: own.flush,
                    whiteSpace: own.whiteSpace, justifies: own.justifies, insets: own.insets, box: own.box, size: own.size, scale: own.scale,
                    lineScale: own.lineScale, clip: own.clip, room: own.room, ellipsis: own.ellipsis, crop: own.crop, clamped: own.clamped,
                    shadow: own.shadow, antialiased: own.antialiased, measuredGlyphs: own.measuredGlyphs, measuredColor: own.measuredColor)
                let at = "y \(y), \(urgent ? "urgent" : "led") band \(clip)"
                XCTAssertLessThan(own.ranges.count, geometry.ranges.count / 3, at)
                let a = try XCTUnwrap(all.render(), at), b = try XCTUnwrap(own.render(), at)
                XCTAssertTrue(a.frame.insetBy(dx: -0.01, dy: -0.01).contains(b.frame), at)
                let union = a.frame.union(b.frame)
                let pa = try XCTUnwrap(canvas(a, over: union, scale: key.scale), at), pb = try XCTUnwrap(canvas(b, over: union, scale: key.scale), at)
                XCTAssertTrue(pa.contains { $0 != 0 }, "\(at): it paints")
                XCTAssertEqual(pa, pb, at)
                bands += 1
                drain(p)
            }
        }
        XCTAssertGreaterThan(bands, 12)
    }
    /// A run's shadow cast 2,000 points down from the paragraph's first line
    /// lands in a band far below it: the band's job lays out that line too,
    /// and paints what a job of every line paints there.
    func testABandsJobLaysOutALineWhoseShadowIsCastIntoIt() throws {
        let session = ExactApp.shared.makeSession(label: "text-band-shadow")
        defer { session.destroy(); RegionTextExecutor.queue.isSuspended = false }
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 800, height: 600))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        let cast = 2000.0, style: [String: Any] = ["font_size": 17.0, "line_height": "100px"]
        var caster = style
        caster["text_shadow"] = ["o": [0.0, cast], "b": 0.0, "c": [255.0, 0.0, 0.0, 255.0]]
        func frames(_ height: Double) -> [[String: Any]] { [
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 800.0, "h": height + 32],
            ["op": "frame", "id": 2, "x": 16.0, "y": 16.0, "w": 700.0, "h": height],
        ] }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "style": style],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "paragraph", "id": 2, "runs": [
                ["id": 3, "parent": 2, "paint": true, "props": ["text": "Caster. "], "style": caster],
                ["id": 4, "parent": 2, "paint": true, "props": ["text": String(repeating: "Reflow keeps every line. ", count: 380)], "style": style],
            ]],
        ] + frames(40000)))
        let node = try XCTUnwrap(p.views[2]), engine = try XCTUnwrap(node.text)
        XCTAssertTrue(node.paragraphSpec().runs.contains { $0.shadow != nil }, "the run keeps its own shadow")
        let layout = try XCTUnwrap(node.paragraphLayout()), first = try XCTUnwrap(layout.baselines.first)
        p.apply(wireBatch(frames(Double(ceil((layout.baselines.last ?? 0) + 100)))))
        window.layoutIfNeeded()
        p.viewport.contentOffset.y = first + cast - 300
        drain(p)
        node.dropTextRaster()
        RegionTextExecutor.queue.isSuspended = true
        p.textRasters.ensure(node, urgent: true)
        let key = try XCTUnwrap(node.textRasterKey), clip = try XCTUnwrap(key.clip, "the paragraph is painted in bands")
        XCTAssertTrue(clip.minY > first + 1000 && (clip.minY...clip.maxY).contains(first + cast), "the band holds the shadow, not its line: \(clip)")
        let own = try XCTUnwrap(p.textRasters.job(node, key: key, engine: engine))
        let geometry = try XCTUnwrap(engine.measuredBreaks(key.spec, width: key.box.width) ?? node.paragraphLayout().map(LineGeometry.init))
        XCTAssertEqual(own.ranges.first?.location, 0, "the casting line is laid out")
        XCTAssertLessThan(own.ranges.count, geometry.ranges.count, "lines past the band's reach are not")
        func job(_ ranges: ArraySlice<CFRange>, _ baselines: ArraySlice<CGFloat>) -> TextRasterJob {
            TextRasterJob(source: own.source, ranges: Array(ranges), baselines: Array(baselines), flush: own.flush,
                whiteSpace: own.whiteSpace, justifies: own.justifies, insets: own.insets, box: own.box, size: own.size, scale: own.scale,
                lineScale: own.lineScale, clip: own.clip, room: own.room, ellipsis: own.ellipsis, crop: own.crop, clamped: own.clamped,
                shadow: own.shadow, antialiased: own.antialiased, measuredGlyphs: own.measuredGlyphs, measuredColor: own.measuredColor)
        }
        let all = try XCTUnwrap(job(geometry.ranges[...], geometry.baselines[...]).render())
        let band = try XCTUnwrap(own.render())
        let unlit = try XCTUnwrap(job(own.ranges.dropFirst(), own.baselines.dropFirst()).render())
        let union = all.frame.union(band.frame).union(unlit.frame)
        let pixels = try [all, band, unlit].map { try XCTUnwrap(canvas($0, over: union, scale: key.scale)) }
        // Compared whole: a failure's message would otherwise print every byte.
        XCTAssertTrue(pixels[0] == pixels[1], "the band paints what every line paints in it")
        XCTAssertTrue(pixels[0] != pixels[2], "the first line's shadow is in the band")
    }
    /// `image`'s mask or pixels, drawn where its frame is in a canvas over
    /// `union`: the bytes of its rows.
    private func canvas(_ image: TextRasterImage, over union: CGRect, scale: CGFloat) -> [UInt8]? {
        let mask: CGImage?, alpha: Bool
        switch image.content {
        case .pixels(let pixels): (mask, alpha) = (pixels, false)
        case .coverage(let coverage): (mask, alpha) = (coverage.mask, true)
        case .drawn(let drawing): (mask, alpha) = (drawing.coverage()?.mask, true)
        }
        let width = Int((union.width * scale).rounded()), height = Int((union.height * scale).rounded())
        guard let mask, let ctx = alpha
            ? CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceGray(),
                        bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue)
            : CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.interpolationQuality = .none
        let frame = image.frame
        ctx.draw(mask, in: CGRect(x: ((frame.minX - union.minX) * scale).rounded(), y: ((union.maxY - frame.maxY) * scale).rounded(),
                                  width: CGFloat(mask.width), height: CGFloat(mask.height)))
        guard let drawn = ctx.makeImage(), let data = drawn.dataProvider?.data as Data? else { return nil }
        let row = drawn.width * drawn.bitsPerPixel / 8
        return (0..<drawn.height).flatMap { data[($0 * drawn.bytesPerRow)..<($0 * drawn.bytesPerRow + row)] }
    }

    /// Two tall paragraphs side by side share one allowance for room ahead
    /// of the port: while one band holds it, the other's is the port's
    /// height, and once that paragraph lets its pixels go the other leads.
    func testTallParagraphsShareTheRoomAheadOfThePort() throws {
        let session = ExactApp.shared.makeSession(label: "text-bands-shared")
        defer { session.destroy(); RegionTextExecutor.queue.isSuspended = false }
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 1600, height: 800))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        let words = Array(repeating: "Why a magazine measures first and draws second.", count: 600).joined(separator: " ")
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": words], "style": ["font_size": 16.0]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": words], "style": ["font_size": 16.0]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 1600.0, "h": 6000.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 800.0, "h": 6000.0],
            ["op": "frame", "id": 3, "x": 800.0, "y": 0.0, "w": 800.0, "h": 6000.0],
        ]))
        window.layoutIfNeeded()
        p.viewport.contentOffset.y = 2000
        drain(p)
        // Drive each band's admission without the pump refilling the other.
        p.scrollPump.reset()
        p.textRasters.slotFreed = nil
        let left = try XCTUnwrap(p.views[2]), right = try XCTUnwrap(p.views[3])
        left.dropTextRaster(); right.dropTextRaster()
        RegionTextExecutor.queue.isSuspended = true
        p.textRasters.ensure(left, urgent: false)
        let port = p.textPreparationRect(left).height
        XCTAssertGreaterThan(try XCTUnwrap(left.textRasterKey?.clip).height, port + 100, "the first leads the port")
        p.textRasters.ensure(right, urgent: false)
        XCTAssertEqual(try XCTUnwrap(right.textRasterKey?.clip).height, p.textPreparationRect(right).height, accuracy: 0.5,
                       "the allowance is taken: the other's band is the port")
        // Shown, then invalidated: its pixels stay up and still hold the allowance
        drain(p)
        XCTAssertNotNil(left.textRaster)
        right.dropTextRaster()
        left.invalidateText()
        RegionTextExecutor.queue.isSuspended = true
        p.textRasters.ensure(right, urgent: false)
        XCTAssertEqual(try XCTUnwrap(right.textRasterKey?.clip).height, p.textPreparationRect(right).height, accuracy: 0.5,
                       "the first's pixels are still up: the other's band is the port")
        // Its pixels gone but a band of it still to paint: that holds the allowance too
        p.textRasters.ensure(left, urgent: false)
        left.dropTextRaster()
        right.dropTextRaster()
        p.textRasters.ensure(right, urgent: false)
        XCTAssertEqual(try XCTUnwrap(right.textRasterKey?.clip).height, p.textPreparationRect(right).height, accuracy: 0.5,
                       "the first's job is still to paint: the other's band is the port")
        drain(p)
        right.dropTextRaster()
        p.textRasters.ensure(right, urgent: false)
        XCTAssertGreaterThan(try XCTUnwrap(right.textRasterKey?.clip).height, port + 100, "the first let it go: the other leads")
    }

    /// A paragraph whose pixels are its words already returns before
    /// `ensure` asks whether it is urgent or what shows: a batch's display
    /// pass asks again of every paragraph the batch gave new words.
    func testEnsureAsksNothingOfAParagraphWhosePixelsAreCurrent() throws {
        let session = fixture("text-current")
        defer { session.destroy() }
        let p = session.presenter
        let node = try XCTUnwrap(p.views[2])
        move(p, y: 100)
        p.paintVisibleText()
        XCTAssertTrue(node.textRasterReady)
        var asked = 0
        func urgent() -> Bool { asked += 1; return true }
        p.textRasters.ensure(node, urgent: urgent())
        XCTAssertEqual(asked, 0)
        node.invalidateText()
        p.textRasters.ensure(node, urgent: urgent())
        XCTAssertEqual(asked, 1, "new words are asked about")
    }

    /// A scroll moves no paragraph in its scroller's content, so the index
    /// the passes read (`TextIndex`) stands across it: one far from the port
    /// is not visited, and one the scroll brings in is painted.
    func testTheIndexSkipsAFarParagraphAndPaintsOneAScrollBringsIn() throws {
        let session = fixture("text-index-scroll")
        defer { session.destroy() }
        let p = session.presenter
        let node = try XCTUnwrap(p.views[2])
        p.viewport.contentSize = CGSize(width: 400, height: 2000)
        move(p, y: 1500)
        var visited: [UInt32] = []
        p.textIndex.visit(p.textViews, reach: 400, viewport: p.viewport) { visited.append($0.id); return true }
        XCTAssertEqual(visited, [], "700 pt below the port's lead")
        let builds = p.textIndex.builds
        p.viewport.contentOffset.y = 1300
        p.paintVisibleText()
        XCTAssertEqual(p.textIndex.builds, builds, "the scroll left the index standing")
        XCTAssertTrue(p.textIsVisible(node))
        XCTAssertTrue(node.textRasterReady, "what the scroll brought in has pixels")
    }

    func testGeometryChangesBuildTheIndexOnlyWhenManyParagraphsAreOwed() throws {
        let session = fixture("text-index-debt")
        defer { session.destroy() }
        let p = session.presenter
        let parent = try XCTUnwrap(p.views[1])
        move(p, y: 1500)
        var paragraphs = (UInt32(3)...401).map { id in
            let node = NodeView(id: id, kind: "text", presenter: p)
            node.frame = CGRect(x: 0, y: 1500, width: 300, height: 40)
            parent.addSubview(node)
            p.textViews[id] = node
            p.noteOwedText(node)
            return node
        }
        XCTAssertEqual(p.textViews.count, 400)
        XCTAssertEqual(p.owedText.count, 400)
        let builds = p.textIndex.builds
        XCTAssertFalse(p.paintVisibleText())
        XCTAssertEqual(p.textIndex.builds, builds + 1, "a dense pass builds the index")

        var warmCandidates: [UInt32] = []
        p.textIndex.visitOwed([2, 400, 401], in: p.textViews, reach: 400, viewport: p.viewport) {
            warmCandidates.append($0.id)
            return true
        }
        XCTAssertEqual(warmCandidates, [], "the current index rejects far paragraphs before clip checks")

        weak var removed: NodeView?
        autoreleasepool {
            let doomed = paragraphs.removeFirst()
            removed = doomed
            doomed.removeFromSuperview()
            p.textViews.removeValue(forKey: doomed.id)
            p.owedText.remove(doomed.id)
        }
        XCTAssertNotNil(removed, "the stale index still holds the removed view until dropped")
        for node in paragraphs.dropLast(2) { node.frame.size.height = 0 }
        XCTAssertEqual(p.owedText, [2, 400, 401])
        let denseBuilds = p.textIndex.builds
        XCTAssertFalse(p.paintVisibleText())
        XCTAssertEqual(p.textIndex.builds, denseBuilds, "a sparse paint pass leaves the index unbuilt")
        XCTAssertNil(removed, "the sparse pass drops the stale index and releases removed views")

        move(p, y: 1600)
        XCTAssertFalse(p.refreshVisibleText())
        XCTAssertEqual(p.textIndex.builds, denseBuilds, "a sparse refresh leaves the index unbuilt")

        move(p, y: 100)
        XCTAssertTrue(p.paintVisibleText())
        XCTAssertTrue(try XCTUnwrap(p.views[2]).textRasterReady)
    }

    func testOwedTextClippingAgreesAcrossTheIndexThreshold() throws {
        let session = fixture("text-index-threshold")
        defer { session.destroy() }
        let p = session.presenter
        let parent = try XCTUnwrap(p.views[1])
        let ids = Array(UInt32(3)...321)
        let creates: [[String: Any]] = ids.map { id in
            ["op": "create", "id": id, "kind": "text",
             "props": ["text": "Paragraph \(id)"], "style": ["font_size": 14.0]]
        }
        p.apply(wireBatch(creates + [["op": "children", "id": 1, "ids": [2] + ids]]))
        p.views[2]?.frame = .zero
        let clipped = NodeView(id: 323, kind: "view", presenter: p)
        clipped.frame = CGRect(x: 50, y: 30, width: 120, height: 100)
        clipped.clipsToBounds = true
        parent.addSubview(clipped)
        let outer = UIScrollView(frame: CGRect(x: 30, y: 140, width: 220, height: 100))
        let inner = UIScrollView(frame: CGRect(x: 5, y: 45, width: 160, height: 100))
        for port in [outer, inner] {
            port.contentInsetAdjustmentBehavior = .never
            port.contentSize = CGSize(width: 240, height: 600)
        }
        parent.addSubview(outer)
        outer.addSubview(inner)
        outer.contentOffset.y = 20
        inner.contentOffset.y = 40
        let mount = PresentationMount(frame: CGRect(x: 60, y: 180, width: 160, height: 100))
        parent.addSubview(mount)
        let overhangingPort = UIScrollView(frame: CGRect(x: 0, y: 0, width: 160, height: 150))
        mount.addSubview(overhangingPort)
        let nestedMount = PresentationMount(frame: CGRect(x: 5, y: 280, width: 160, height: 100))
        outer.addSubview(nestedMount)
        let farFrame = CGRect(x: 20, y: 1500, width: 100, height: 24)
        let placements: [(UIView, CGRect)] = [
            (parent, CGRect(x: 20, y: 95, width: 100, height: 24)),
            (parent, CGRect(x: 20, y: 30, width: 100, height: 24)),
            (parent, CGRect(x: 22, y: 96, width: 100, height: 24)),
            (clipped, CGRect(x: 10, y: -50, width: 90, height: 20)),
            (parent, CGRect(x: 20, y: 500, width: 100, height: 24)),
            (parent, farFrame),
            (inner, CGRect(x: 10, y: 45, width: 100, height: 24)),
            (inner, CGRect(x: 10, y: 260, width: 100, height: 24)),
            (inner, .zero),
            (mount, CGRect(x: 10, y: 120, width: 100, height: 24)),
            (nestedMount, CGRect(x: 10, y: -610, width: 100, height: 24)),
            (overhangingPort, CGRect(x: 10, y: 120, width: 100, height: 20)),
        ]
        // IDs 3...42 include 3 zero-size nodes (11, 23, 35); adding 43...45 puts
        // owedText at 40 = 320 / 8 on the sparse side, and 46 tips it to 41 (dense).
        let activeIDs = Array(UInt32(3)...45)
        let active: [(NodeView, CGRect)] = try activeIDs.map { id in
            let node = try XCTUnwrap(p.views[id])
            let (container, frame) = id <= 42 ? placements[Int(id - 3) % placements.count] : (parent, farFrame)
            if node.superview !== container { container.addSubview(node) }
            return (node, frame)
        }
        let tipping = try XCTUnwrap(p.views[46])
        let metrics = TextRenderMetrics.shared
        for seed: UInt32 in [3, 17, 29] {
            var random = seed
            outer.frame.origin.y = seed == 29 ? 1100 : 140
            for (node, frame) in active {
                random = 1_664_525 &* random &+ 1_013_904_223
                let offset = CGFloat((random >> 16) % 9)
                node.frame = frame.offsetBy(dx: offset, dy: offset)
            }
            tipping.frame = .zero
            XCTAssertLessThan(try XCTUnwrap(p.views[4]).frame.minY, try XCTUnwrap(p.views[3]).frame.minY,
                              "ID 4 sits above ID 3 so geometric order disagrees with ID order")
            let reach = p.viewport.bounds.height
            func acceptedIDs(reach: CGFloat) -> [UInt32] {
                activeIDs.filter { id in
                    guard let node = p.views[id], !node.bounds.isEmpty else { return false }
                    let band = reach == 0 ? p.textScrollportRect(node) : p.textPreparationRect(node)
                    return !band.isEmpty
                }
            }
            p.textClips = nil
            let expectedVisible = acceptedIDs(reach: 0)
            let expectedLead = acceptedIDs(reach: reach)
            XCTAssertTrue(expectedVisible.contains(3) && expectedVisible.contains(4))
            XCTAssertFalse(expectedVisible.contains(7))
            XCTAssertTrue(expectedLead.contains(7), "the lead includes the paragraph below the viewport")
            XCTAssertEqual(expectedVisible.contains(9), seed != 29, "the outer scrollport can hide the inner one's text")
            XCTAssertEqual(expectedLead.contains(9), seed != 29)
            XCTAssertFalse(expectedVisible.contains(11), "a zero-size paragraph has no band")
            XCTAssertFalse(expectedLead.contains(11))
            XCTAssertTrue(expectedVisible.contains(12), "the mount lets text overflow")
            XCTAssertFalse(expectedVisible.contains(13))
            XCTAssertTrue(expectedLead.contains(13), "the outer scrollport limits the lead")
            XCTAssertTrue(expectedVisible.contains(14), "the scrollport can show text beyond the mount")

            p.textClips = TextClips(p.viewport, soon: 0, reach: reach)
            XCTAssertEqual(acceptedIDs(reach: 0), expectedVisible, "TextClips agrees with the walk at reach 0")
            XCTAssertEqual(acceptedIDs(reach: reach), expectedLead, "TextClips agrees with the walk at lead reach")
            p.textClips = nil

            for dense in [false, true] {
                for (node, _) in active { node.dropTextRaster() }
                tipping.dropTextRaster()
                p.textRasters.dropKept()
                tipping.frame = dense ? farFrame : .zero
                // Ensure the index is stale even when tipping's frame did not change size.
                NodeView.textGeometry &+= 1
                XCTAssertEqual(p.textViews.count, 320)
                XCTAssertEqual(p.owedText.count, dense ? 41 : 40)
                let builds = p.textIndex.builds
                metrics.start()
                XCTAssertTrue(p.paintVisibleText())
                metrics.stop()
                let rows = try XCTUnwrap(metrics.snapshot(origin: 0)["rows"] as? [[Any]])
                let published = rows.compactMap { row -> UInt32? in
                    let kind = (row[2] as? Int).flatMap(TextRenderMetrics.Kind.init(rawValue:))
                    guard kind == .publishPixels || kind == .publishSingleColor else { return nil }
                    return row[3] as? UInt32
                }
                XCTAssertEqual(published, expectedVisible, "seed \(seed), dense \(dense): urgent publication follows ID order")
                XCTAssertEqual(p.textIndex.builds, builds + (dense ? 1 : 0), "seed \(seed), dense \(dense)")
            }

            let sparseOwed = Set(activeIDs.filter { p.views[$0]?.bounds.isEmpty == false })
            let denseOwed = sparseOwed.union([46])
            XCTAssertEqual(sparseOwed.count, 40)
            tipping.frame = farFrame
            p.textClips = TextClips(p.viewport, soon: 0, reach: reach)
            let index = TextIndex()
            for owed in [sparseOwed, denseOwed] {
                var accepted: [UInt32] = []
                index.visitOwed(owed, in: p.textViews, reach: reach, viewport: p.viewport) { node in
                    if !p.textPreparationRect(node).isEmpty { accepted.append(node.id) }
                    return true
                }
                XCTAssertEqual(index.builds, owed == sparseOwed ? 0 : 1)
                XCTAssertEqual(accepted.sorted(), expectedLead, "seed \(seed), lead reach, owed \(owed.count)")
            }
            p.textClips = nil
        }
    }

    func testWarmDenseOwedVisitStopsAtTheFirstNearbyParagraph() throws {
        let session = fixture("text-index-early-exit")
        defer { session.destroy() }
        let p = session.presenter
        let parent = try XCTUnwrap(p.views[1])
        let views = Dictionary(uniqueKeysWithValues: (UInt32(3)...34).map { id in
            let node = NodeView(id: id, kind: "text", presenter: p)
            node.frame = CGRect(x: 0, y: 500 - CGFloat(id), width: 100, height: 24)
            parent.addSubview(node)
            return (id, node)
        })
        let reach = p.viewport.bounds.height
        let index = TextIndex()
        var first: UInt32?
        index.visit(views, reach: reach, viewport: p.viewport) { first = $0.id; return false }
        XCTAssertEqual(first, 34)
        var visited: [UInt32] = []
        index.visitOwed(Set(views.keys), in: views, reach: reach, viewport: p.viewport) {
            visited.append($0.id)
            return false
        }
        XCTAssertEqual(visited, [34], "the proximity check stops in index order")
        XCTAssertEqual(index.builds, 1)
    }

    /// A document in its mount, under a native container (r27's inbox), is
    /// indexed by its place in the mount as it is in the viewport: a far
    /// paragraph is not visited every pass.
    func testTheIndexSkipsAFarParagraphInTheDocumentsMount() throws {
        let session = fixture("text-index-mount")
        defer { session.destroy() }
        let p = session.presenter
        window.addSubview(p.documentMount)
        p.hostDocument(fixed: true)
        XCTAssertTrue(p.documentFixed)
        move(p, y: 1500)
        var visited: [UInt32] = []
        p.textIndex.visit(p.textViews, reach: 400, viewport: p.viewport) { visited.append($0.id); return true }
        XCTAssertEqual(visited, [], "1,100 pt below the mount's bounds, past the reach")
        move(p, y: 300)
        p.textIndex.visit(p.textViews, reach: 0, viewport: p.viewport) { visited.append($0.id); return true }
        XCTAssertEqual(visited, [2], "in the mount's bounds")
    }

    /// The clips a refresh finds once per ancestor (`TextClips`) meet as
    /// boxes in the viewport's space, which a rotated parent's are not:
    /// under a transform the walk answers, as it does with none.
    func testTheMemoAnswersAsTheWalkUnderARotatedClip() throws {
        let session = fixture("text-rotated-clip")
        defer { session.destroy() }
        let p = session.presenter
        let parent = try XCTUnwrap(p.views[1]), node = try XCTUnwrap(p.views[2])
        parent.frame = CGRect(x: 100, y: 100, width: 100, height: 100)
        parent.clipsToBounds = true
        parent.transform = CGAffineTransform(rotationAngle: .pi / 4)
        // Below the parent's own bounds, inside their rotated bounding box.
        node.frame = CGRect(x: 0, y: 120, width: 100, height: 20)
        let walked = p.textScrollportRect(node)
        XCTAssertTrue(walked.isEmpty, "\(walked)")
        p.textClips = TextClips(p.viewport, soon: 0, reach: 0)
        defer { p.textClips = nil }
        XCTAssertEqual(p.textScrollportRect(node), walked)
    }

    func testTheMemoAnswersAsTheWalkForAScaledParagraphUnderNestedClips() throws {
        let session = fixture("text-scaled-nested-clip")
        defer { session.destroy() }
        let p = session.presenter
        let parent = try XCTUnwrap(p.views[1]), node = try XCTUnwrap(p.views[2])
        let outer = UIView(frame: CGRect(x: 500, y: 0, width: 100, height: 100))
        outer.clipsToBounds = true
        parent.addSubview(outer)
        let inner = UIView(frame: CGRect(x: 950, y: 0, width: 100, height: 100))
        inner.clipsToBounds = true
        outer.addSubview(inner)
        node.removeFromSuperview()
        node.frame = CGRect(x: 0, y: 0, width: 20, height: 20)
        node.transform = CGAffineTransform(scaleX: 4, y: 4)
        inner.addSubview(node)
        let reach = p.viewport.bounds.height
        let walked = p.textPreparationRect(node)
        XCTAssertEqual(walked, CGRect(x: 0, y: 0, width: 20, height: 20))
        p.textClips = TextClips(p.viewport, soon: 0, reach: reach)
        defer { p.textClips = nil }
        XCTAssertEqual(p.textPreparationRect(node), walked)
    }

    /// Regression for expo/exact#1935: fallback text drawn into `NodeView`'s
    /// backing store before `showTextRaster` installs the raster layer must be
    /// cleared so a subsequent equal-width `wordsOnly` update does not paint
    /// new digits over stale fallback digits.
    func testShowTextRasterClearsFallbackBackingStoreOnEqualWidthUpdates() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "Core Animation displays a layer only in a scene's window")
        }
        let session = ExactApp.shared.makeSession(label: "text-fallback-clear")
        let p = session.presenter
        let hostedWindow = UIWindow(windowScene: scene)
        hostedWindow.frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        p.viewport.frame = hostedWindow.bounds
        hostedWindow.addSubview(p.viewport)
        hostedWindow.makeKeyAndVisible()
        defer { session.destroy(); hostedWindow.isHidden = true; RegionTextExecutor.queue.isSuspended = false }
        let styleBase: [String: Any] = [
            "font_family": "Menlo",
            "font_size": 24.0,
            "text_color": [0.0, 0.0, 0.0, 255.0],
        ]
        let boxDrawnStyle: [String: Any] = [
            "font_family": "Menlo",
            "font_size": 24.0,
            "text_color": [0.0, 0.0, 0.0, 255.0],
            "border_width_top": 1.0,
            "border_width_bottom": 2.0,
            "border_color_top": [255.0, 0.0, 0.0, 255.0],
            "border_color_bottom": [0.0, 0.0, 255.0, 255.0],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "8.90%"], "style": styleBase],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "8.90%"], "style": boxDrawnStyle],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "8.30%"], "style": styleBase],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "8.30%"], "style": boxDrawnStyle],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 120.0, "h": 36.0],
            ["op": "frame", "id": 3, "x": 10.0, "y": 60.0, "w": 120.0, "h": 36.0],
            ["op": "frame", "id": 4, "x": 200.0, "y": 10.0, "w": 120.0, "h": 36.0],
            ["op": "frame", "id": 5, "x": 200.0, "y": 60.0, "w": 120.0, "h": 36.0],
        ]))
        let plain = try XCTUnwrap(p.views[2]), boxed = try XCTUnwrap(p.views[3])
        let plainRef = try XCTUnwrap(p.views[4]), boxedRef = try XCTUnwrap(p.views[5])
        hostedWindow.layoutIfNeeded()
        // Force both target nodes to paint initial fallback text ("8.90%") directly
        // into their CALayer backing store before async rasterization lands.
        RegionTextExecutor.queue.isSuspended = true
        p.textRasters.dropKept()
        for node in [plain, boxed] {
            node.dropTextRaster()
            p.textRasters.ensure(node, urgent: false)
            let failedKey = try XCTUnwrap(node.textRasterKey, "ensure assigned a raster key")
            node.showTextRaster(nil, for: failedKey)
            node.layer.displayIfNeeded()
            XCTAssertTrue(node.drewFallbackText, "node \(node.id) painted fallback text into its backing store")
            XCTAssertNotNil(node.layer.contents, "fallback paint populated backing store for node \(node.id)")
            // Clear the failed bit so subsequent rasterization succeeds, leaving
            // stale "8.90%" pixels in the backing store.
            node.textRasterFailed = false
            node.textRasterKey = nil
        }
        XCTAssertFalse(plain.boxDrawn, "plain paragraph uses layer fast path (clears contents on display)")
        XCTAssertTrue(boxed.boxDrawn, "multi-color bordered paragraph exercises backing-store repaint branch")
        RegionTextExecutor.queue.isSuspended = false
        // Settle initial rasters ("8.90%" for targets, "8.30%" for references).
        p.paintVisibleText()
        p.textRasters.settleVisible([plain, boxed, plainRef, boxedRef])
        for node in [plain, boxed, plainRef, boxedRef] {
            XCTAssertFalse(node.drewFallbackText, "showTextRaster cleared fallback flag for node \(node.id)")
            node.layer.displayIfNeeded()
            node.textRasterLayer?.displayIfNeeded()
        }
        XCTAssertNil(plain.layer.contents, "plain paragraph dropped its fallback backing store once rasterised")
        // Equal-width wordsOnly update: "8.90%" -> "8.30%" (no frame op, boxChanged == false).
        p.apply(wireBatch([
            ["op": "props", "id": 2, "set": ["text": "8.30%"]],
            ["op": "props", "id": 3, "set": ["text": "8.30%"]],
        ]))
        p.paintVisibleText()
        p.textRasters.settleVisible([plain, boxed])
        for node in [plain, boxed] {
            node.layer.displayIfNeeded()
            node.textRasterLayer?.displayIfNeeded()
        }
        func render(_ view: NodeView) -> [UInt8] {
            let w = Int(view.bounds.width), h = Int(view.bounds.height)
            let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            ctx.translateBy(x: 0, y: CGFloat(h))
            ctx.scaleBy(x: 1, y: -1)
            view.layer.render(in: ctx)
            return Array(UnsafeBufferPointer(start: ctx.data!.bindMemory(to: UInt8.self, capacity: w * h * 4), count: w * h * 4))
        }
        XCTAssertEqual(render(plain), render(plainRef), "plain paragraph shows only 8.30% with no stale 8.90% overlap")
        XCTAssertEqual(render(boxed), render(boxedRef), "boxDrawn paragraph shows only 8.30% with no stale 8.90% overlap")
    }

    /// A batch that resizes a visible paragraph's box paints it for the batch's frame (`paintVisibleText` once a frame
    /// moved, #2471), as UIKit draws a label's new size in the commit that sets it: the frame never shows the old pixels
    /// stretched into the new box.
    func testAParagraphABatchResizesIsPaintedBeforeTheCommit() throws {
        let session = ExactApp.shared.makeSession(label: "text-batch-resize")
        defer {
            session.destroy()
            RegionTextExecutor.queue.isSuspended = false
            window?.isHidden = true
        }
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        // Hold workers so only painting during the batch can supply pixels.
        RegionTextExecutor.queue.isSuspended = true
        p.textRasters.dropKept()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text",
             "props": ["text": "Why a magazine measures first and draws second"], "style": ["font_size": 16.0]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 16.0, "y": 40.0, "w": 360.0, "h": 30.0],
        ]))
        let node = try XCTUnwrap(p.views[2])
        let first = try XCTUnwrap(node.textRasterKey, "the new paragraph is painted in its batch")
        p.apply(wireBatch([
            ["op": "frame", "id": 2, "x": 16.0, "y": 40.0, "w": 200.0, "h": 60.0],
        ]))
        let resized = try XCTUnwrap(node.textRasterKey, "the resized paragraph is painted in its batch")
        XCTAssertNotEqual(resized.size, first.size)
        XCTAssertEqual(resized.size, node.paragraphBox().size)
        XCTAssertTrue(node.textRasterReady)
    }

    /// A paragraph a native fade reveals, with no batch or scroll, paints on the main thread as its layer displays, as
    /// any visible paragraph does, rather than waiting for a worker as if it were off screen
    func testAParagraphANativeFadeRevealsPaintsWhenItDisplays() throws {
        let session = ExactApp.shared.makeSession(label: "text-native-fade")
        defer {
            session.destroy()
            RegionTextExecutor.queue.isSuspended = false
            window?.isHidden = true
        }
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        // Hold workers so only main-thread painting can supply pixels
        RegionTextExecutor.queue.isSuspended = true
        p.textRasters.dropKept()
        // The paragraph's parent presented transparent, as a fade starts
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["background_color": [255, 255, 255, 255]]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Faded in"], "style": ["font_size": 16.0]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "children", "id": 2, "ids": [3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 200.0],
            ["op": "frame", "id": 3, "x": 16.0, "y": 40.0, "w": 360.0, "h": 30.0],
            ["op": "present", "id": 2, "property": "opacity", "x": 0.0, "y": 0.0],
        ]))
        let wrapper = try XCTUnwrap(p.views[2], "the paragraph's parent")
        let paragraph = try XCTUnwrap(p.views[3], "the paragraph")
        XCTAssertEqual(wrapper.alpha, 0)
        XCTAssertFalse(paragraph.textRasterReady, "hidden by its parent's alpha, it is not painted")
        wrapper.alpha = 1
        XCTAssertTrue(p.textIsVisible(paragraph))
        paragraph.layer.setNeedsDisplay()
        paragraph.layer.displayIfNeeded()
        XCTAssertTrue(paragraph.textRasterReady, "shown, it paints as it displays")
    }

    /// #2471: when a batch moves a scroll offset (such as a following list shifting
    /// to its measured end) or moves frames while `applying`, previously offscreen
    /// paragraphs newly inside the viewport must paint before the frame commits.
    func testBatchScrollShiftAndFrameMovePaintNewlyVisibleOffscreenTextBeforeCommit() throws {
        let session = ExactApp.shared.makeSession(label: "text-batch-scroll-shift")
        defer {
            session.destroy()
            RegionTextExecutor.queue.isSuspended = false
            window?.isHidden = true
        }
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()

        // Hold workers so only synchronous main-thread painting during apply can supply pixels.
        RegionTextExecutor.queue.isSuspended = true
        p.textRasters.dropKept()

        // Batch 1: top paragraph visible, three lower paragraphs below the 400 pt viewport.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Visible intro line"], "style": ["font_size": 16.0]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Landed block one"], "style": ["font_size": 16.0]],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "Landed block two"], "style": ["font_size": 16.0]],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Landed block three"], "style": ["font_size": 16.0]],
            ["op": "create", "id": 6, "kind": "text", "props": ["text": "Frame-moved paragraph"], "style": ["font_size": 16.0]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "content", "id": 1, "w": 400.0, "h": 1600.0],
            ["op": "frame", "id": 2, "x": 16.0, "y": 40.0, "w": 360.0, "h": 30.0],
            ["op": "frame", "id": 3, "x": 16.0, "y": 900.0, "w": 360.0, "h": 30.0],
            ["op": "frame", "id": 4, "x": 16.0, "y": 960.0, "w": 360.0, "h": 30.0],
            ["op": "frame", "id": 5, "x": 16.0, "y": 1020.0, "w": 360.0, "h": 30.0],
            ["op": "frame", "id": 6, "x": 16.0, "y": 1500.0, "w": 360.0, "h": 30.0],
        ]))
        window.layoutIfNeeded()
        XCTAssertTrue(try XCTUnwrap(p.views[2]).textRasterReady, "initially visible text paints in batch 1")
        for id: UInt32 in [3, 4, 5, 6] {
            let node = try XCTUnwrap(p.views[id])
            XCTAssertFalse(node.textRasterReady, "offscreen node \(id) stays unpainted while workers are suspended")
            XCTAssertNil(node.textRaster)
        }

        // Batch 2: move scroll offset inside the batch (no text prop changes), exposing nodes 3..5.
        p.apply(wireBatch([
            ["op": "props", "id": 1, "set": ["scrollTop": "860"]],
        ]))
        for id: UInt32 in [3, 4, 5] {
            let node = try XCTUnwrap(p.views[id])
            XCTAssertTrue(p.textIsVisible(node), "node \(id) is inside the scrolled viewport")
            XCTAssertTrue(node.textRasterReady, "node \(id) must paint before the scroll-shift batch commits")
            XCTAssertNotNil(node.textRaster, "node \(id) must have pixels before commit")
        }
        XCTAssertFalse(try XCTUnwrap(p.views[6]).textRasterReady, "node 6 is still below the viewport")

        // Batch 3: shift node 6's frame into the visible band without moving scrollTop.
        p.apply(wireBatch([
            ["op": "frame", "id": 6, "x": 16.0, "y": 1080.0, "w": 360.0, "h": 30.0],
        ]))
        let movedNode = try XCTUnwrap(p.views[6])
        XCTAssertTrue(p.textIsVisible(movedNode))
        XCTAssertTrue(movedNode.textRasterReady, "frame-moved node 6 must paint before batch commits")
        XCTAssertNotNil(movedNode.textRaster)
    }

    /// A fast scroll expands discovery beyond one viewport (`abs(velocity) / 4`):
    /// a tall banded paragraph discovered in that lead must prepare a clamped
    /// band at the edge the reader reaches first rather than an empty clip that
    /// latches `textRasterFailed`, and an out-of-reach `ensure` must skip it
    /// cleanly instead of failing it.
    func testFastScrollAheadOfTallParagraphPreparesBandWithoutFailing() throws {
        let session = ExactApp.shared.makeSession(label: "text-fast-tall-band")
        defer { session.destroy(); RegionTextExecutor.queue.isSuspended = false; window?.isHidden = true }
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 800, height: 800))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        let words = Array(repeating: "Why a magazine measures first and draws second.", count: 600).joined(separator: " ")
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": words], "style": ["font_size": 16.0]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 800.0, "h": 11000.0],
            // 1,200 pt below the 800 pt viewport: past one viewport, within velocity 10,000 pt/s reach (2,500 pt).
            ["op": "frame", "id": 2, "x": 0.0, "y": 2000.0, "w": 800.0, "h": 6000.0],
        ]))
        window.layoutIfNeeded()
        p.viewport.contentSize = CGSize(width: 800, height: 11000)
        p.scrollPump.reset()
        p.textRasters.slotFreed = nil
        let node = try XCTUnwrap(p.views[2])
        node.dropTextRaster()

        // Downward fling: discovers node at distance 1,200 (< reach 2,500) and prepares its top edge.
        p.refreshVisibleText(velocity: 10000)
        drain(p)
        XCTAssertFalse(node.textRasterFailed, "fast-scroll lead must not latch textRasterFailed")
        XCTAssertTrue(node.canRasterText)
        XCTAssertTrue(node.textRasterReady, "lead band should finish rendering")
        XCTAssertNotNil(node.textRaster)
        let downClip = try XCTUnwrap(node.textRasterKey?.clip)
        XCTAssertLessThanOrEqual(downClip.minY, 0, "downward lead prepares from the paragraph's top edge")
        XCTAssertLessThanOrEqual(downClip.height, 1600 + 1, "clamped preparation stays within a bounded band")

        // Scrolling into view keeps using the rasterizer.
        p.viewport.contentOffset.y = 2000
        p.paintVisibleText()
        XCTAssertFalse(node.textRasterFailed)
        XCTAssertTrue(node.textRasterReady)
        XCTAssertNotNil(node.textRaster)

        // Upward fling from below: paragraph [2000, 8000] sits 1,200 pt above viewport [9200, 10000].
        p.viewport.contentOffset.y = 9200
        node.dropTextRaster()
        p.refreshVisibleText(velocity: -10000)
        drain(p)
        XCTAssertFalse(node.textRasterFailed, "upward fast-scroll lead must not latch textRasterFailed")
        XCTAssertTrue(node.textRasterReady)
        let upClip = try XCTUnwrap(node.textRasterKey?.clip)
        XCTAssertGreaterThanOrEqual(upClip.maxY, 6000, "upward lead prepares the paragraph's bottom edge")
        XCTAssertLessThanOrEqual(upClip.height, 1600 + 1, "upward lead stays within a bounded band")

        // Direct ensure while completely out of reach skips cleanly without failing the paragraph.
        p.viewport.contentOffset.y = 0
        node.dropTextRaster()
        RegionTextExecutor.queue.isSuspended = true
        XCTAssertTrue(p.textRasters.ensure(node, urgent: false))
        XCTAssertEqual(p.textRasters.inFlight, 0, "out-of-reach banded paragraph submits no empty job")
        XCTAssertFalse(node.textRasterFailed)
        XCTAssertTrue(node.canRasterText)
    }

    func testEmojiMeasuredGlyphsMatchesCTLineDrawPixels() throws {
        let engine = TextEngine(resolve: { _ in nil })
        let run = Run(text: "Hello 😍👍🇫🇷 café\nSecond line 🚀", size: 17, weight: 400, family: 0, italic: false, lineHeight: 22, letterSpacing: 0)
        let spec = Spec(runs: [run], align: 0, lineClamp: 0, color: [17, 27, 33, 255], overflowWrap: 0, direction: 0, whiteSpace: 0, strut: nil)
        let width: CGFloat = 240
        let paragraph = engine.paragraph(spec, width: width)
        let glyphs = try XCTUnwrap(MeasuredGlyphs(paragraph, spec: spec, width: width))
        XCTAssertTrue(glyphs.hasColorGlyphs, "emoji paragraph should produce MeasuredGlyphs with hasColorGlyphs")
        let geometry = LineGeometry(paragraph)
        let source = engine.attributed(spec)
        let insets = paragraph.insets
        let box = CGRect(x: 0, y: 0, width: width, height: paragraph.height)
        let color = TextEngine.color(spec.color).cgColor

        let fastJob = TextRasterJob(source: NSAttributedString(), ranges: geometry.ranges, baselines: geometry.baselines,
            flush: 0, whiteSpace: 0, justifies: false, insets: LineInsets(),
            box: box, size: box.size, scale: 2, clip: nil, room: nil,
            ellipsis: false, crop: true, clamped: nil, shadow: nil, antialiased: false,
            measuredGlyphs: glyphs, measuredColor: color)
        let slowJob = TextRasterJob(source: source, ranges: geometry.ranges, baselines: geometry.baselines,
            flush: 0, whiteSpace: 0, justifies: false, insets: insets,
            box: box, size: box.size, scale: 2, clip: nil, room: nil,
            ellipsis: false, crop: true, clamped: nil, shadow: nil, antialiased: false,
            measuredGlyphs: nil, measuredColor: color)

        let fastImg = try XCTUnwrap(fastJob.render())
        let slowImg = try XCTUnwrap(slowJob.render())
        XCTAssertEqual(fastImg.frame, slowImg.frame)
        guard case .pixels(let fastCG) = fastImg.content, case .pixels(let slowCG) = slowImg.content else {
            return XCTFail("both emoji rasters should produce RGBA pixels")
        }
        XCTAssertEqual(fastCG.width, slowCG.width)
        XCTAssertEqual(fastCG.height, slowCG.height)
        func rgba(_ img: CGImage) -> [UInt8] {
            var buf = [UInt8](repeating: 0, count: img.width * img.height * 4)
            let ctx = CGContext(data: &buf, width: img.width, height: img.height, bitsPerComponent: 8,
                                bytesPerRow: img.width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            ctx.draw(img, in: CGRect(x: 0, y: 0, width: img.width, height: img.height))
            return buf
        }
        let a = rgba(fastCG), b = rgba(slowCG)
        XCTAssertEqual(a, b, "MeasuredGlyphs RGBA emoji path must be pixel-identical to CTLineDraw")
    }

    func testParkTextRasterRecyclesInkLayerAndSwitchesBackToBareCoverage() throws {
        let session = fixture("text-park-ink-layer")
        defer { session.destroy() }
        let p = session.presenter
        let node = try XCTUnwrap(p.views[2])
        p.apply(wireBatch([
            ["op": "props", "id": 2, "set": ["text": "Emoji 😍"]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 40.0],
        ]))
        p.paintVisibleText()
        p.textRasters.settleVisible([node])
        let firstInk = try XCTUnwrap(node.textRasterLayer as? InkLayer, "emoji paragraph should use InkLayer")
        let firstBox = try XCTUnwrap(node.textBoxLayer, "emoji paragraph should use TextBoxLayer")
        XCTAssertNotNil(firstInk.contents)

        // Parking keeps the InkLayer + TextBoxLayer mounted and only clears contents.
        node.parkTextRaster()
        XCTAssertTrue(node.textRasterLayer === firstInk, "parkTextRaster should retain InkLayer")
        XCTAssertTrue(node.textBoxLayer === firstBox, "parkTextRaster should retain TextBoxLayer")
        XCTAssertNil(firstInk.contents, "parkTextRaster should release CGImage contents")

        // Reusing for another emoji text reuses the exact InkLayer + TextBoxLayer.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "Another 🚀"]]]))
        p.paintVisibleText()
        p.textRasters.settleVisible([node])
        XCTAssertTrue(node.textRasterLayer === firstInk, "emoji reuse should keep the parked InkLayer")
        XCTAssertTrue(node.textBoxLayer === firstBox, "emoji reuse should keep the parked TextBoxLayer")
        XCTAssertNotNil(firstInk.contents)

        // Switching from parked InkLayer to single-color text drops the unnecessary TextBoxLayer.
        node.parkTextRaster()
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "Plain text"]]]))
        p.paintVisibleText()
        p.textRasters.settleVisible([node])
        XCTAssertTrue(node.textRasterLayer is CoverageLayer, "single-color text should switch to CoverageLayer")
        XCTAssertNil(node.textBoxLayer, "single-color text after parked InkLayer should drop TextBoxLayer")
    }
}
#endif
