#if os(macOS)
import AppKit
import IOSurface
import XCTest
@testable import ExactKit
@testable import ExactImages

final class TextRasterMacTests: XCTestCase {
    private var session: ExactSession!
    private var window: NSWindow!

    private func fixture() -> Presenter {
        _ = NSApplication.shared
        session = ExactApp.shared.makeSession(label: "text-kept-mac")
        let p = session.presenter
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300),
                          styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        // The data activation that follows a session's first draw lands an
        // empty batch at a turn no test chooses, and a batch in a new text
        // namespace draws every paragraph again: these tests have no data.
        session.activatedGeneration = session.generation
        let scale = p.viewport.pixelScale ?? 1
        let width = 480 / Double(scale), height = 48 / Double(scale)
        RegionTextExecutor.queue.isSuspended = true
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Repeated label"]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Repeated label"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 2000.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 500.0, "w": width, "h": height],
            ["op": "frame", "id": 3, "x": 0.0, "y": 600.0, "w": width, "h": height],
        ]))
        p.stopPump()
        p.textRasters.slotFreed = nil
        return p
    }

    override func tearDown() {
        session?.presenter.reset()
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        window?.close()
        session?.destroy()
        window = nil; session = nil
        super.tearDown()
    }

    func testRepeatedLabelsReuseACompletedSurfaceWithoutAWorker() throws {
        let p = fixture()
        let first = try XCTUnwrap(p.views[2]), next = try XCTUnwrap(p.views[3])
        XCTAssertTrue(first.canRasterText)
        XCTAssertTrue(p.textRasters.ensure(first, urgent: true))
        let pixels = try XCTUnwrap(first.textRaster)
        XCTAssertTrue(p.textRasters.ensure(next, urgent: false))
        XCTAssertTrue(next.textRasterReady, "a completed label needs no worker")
        XCTAssertTrue(next.textRaster === pixels, "layers share immutable pixels")
    }

    /// A rebound row's label shows none of the old item's pixels: they go
    /// at its `renew`, and the new item's first pixels come as it shows.
    func testARenewedLabelKeepsNoneOfTheOldItemsPixels() throws {
        let p = fixture()
        let label = try XCTUnwrap(p.views[2])
        XCTAssertTrue(p.textRasters.ensure(label, urgent: true))
        XCTAssertNotNil(label.textRaster)
        p.renew(2)
        XCTAssertNil(label.textRaster, "the old item's label is not shown under the new")
        XCTAssertNil(label.textRasterKey)
    }

    private func pixels(_ surface: IOSurface) -> Data {
        CapturePixels.bytes(TextRasterImage(surface, frame: .zero, covered: .zero, headroom: 0))
    }

    private func paint(_ node: NodeView, with rasters: TextRasterizer, spec: Spec? = nil) throws -> IOSurface {
        node.dropTextRaster()
        node.textLayoutValid = false
        if let spec { node.cachedTextSpec = spec }
        XCTAssertTrue(rasters.ensure(node, urgent: true))
        return try XCTUnwrap(node.textRaster)
    }

    func testRenderingInputsAndFontNamespacesCannotReuseStalePixels() throws {
        let p = fixture(), rasters = TextRasterizer()
        let node = try XCTUnwrap(p.views[2]), engine = try XCTUnwrap(node.text)
        let original = node.paragraphSpec(), size = node.frame.size
        let first = try paint(node, with: rasters)
        var variants: [Spec] = []
        var changed = original; changed.runs[0].text = "Different label"; variants.append(changed)
        changed = original; changed.runs[0].size += 2; variants.append(changed)
        changed = original; changed.runs[0].weight = 700; variants.append(changed)
        changed = original; changed.runs[0].family = 1; variants.append(changed)
        changed = original; changed.color = [255, 0, 0, 255]; variants.append(changed)
        changed = original; changed.align = 2; variants.append(changed)
        changed = original; changed.lineClamp = 1; variants.append(changed)
        changed = original; changed.ellipsis = true; variants.append(changed)
        changed = original; changed.antialiased.toggle(); variants.append(changed)
        for spec in variants {
            let image = try paint(node, with: rasters, spec: spec)
            XCTAssertFalse(image === first)
        }
        XCTAssertTrue(try paint(node, with: rasters, spec: original) === first)
        node.frame.size.width += 10
        XCTAssertFalse(try paint(node, with: rasters) === first, "wrapping width")
        node.frame.size = size
        node.kernelContentBox = node.bounds.insetBy(dx: 4, dy: 0)
        XCTAssertFalse(try paint(node, with: rasters, spec: original) === first, "content box")
        node.kernelContentBox = nil
        p.viewport.magnification = 1.25
        XCTAssertFalse(try paint(node, with: rasters, spec: original) === first, "pixel scale")
        p.viewport.magnification = 1
        engine.install(nil)
        let catalog = try paint(node, with: rasters, spec: original)
        XCTAssertFalse(catalog === first, "a family index may now name another font")
        engine.setLineScale(engine.lineScale == 1 ? 2 : 1)
        XCTAssertFalse(try paint(node, with: rasters, spec: original) === catalog, "line-box rounding")
    }

    func testWorkersKeepCompletedPixelsAndCannotReseedAnOldNamespace() throws {
        let p = fixture(), rasters = p.textRasters
        let first = try XCTUnwrap(p.views[2]), next = try XCTUnwrap(p.views[3])
        XCTAssertTrue(rasters.ensure(first, urgent: false))
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        RegionTextExecutor.queue.isSuspended = true
        let rendered = try XCTUnwrap(first.textRaster)
        next.dropTextRaster()
        XCTAssertTrue(rasters.ensure(next, urgent: false))
        XCTAssertTrue(next.textRasterReady)
        XCTAssertTrue(next.textRaster === rendered)

        let old = rasters
        let engine = try XCTUnwrap(first.text)
        engine.install(nil)
        first.dropTextRaster()
        XCTAssertTrue(old.ensure(first, urgent: false))
        engine.install(nil)
        let current = try paint(next, with: old)
        p.stopPump()
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        RegionTextExecutor.queue.isSuspended = true
        XCTAssertNil(first.textRaster, "an obsolete font worker cannot publish")
        XCTAssertTrue(old.ensure(first, urgent: false))
        XCTAssertEqual(RegionTextExecutor.queue.operationCount, 0, "cache hit submits no redundant worker")
        XCTAssertTrue(first.textRaster === current, "the old worker cannot replace current cached pixels")
    }

    func testPlainTextTemplateMatchesColdSpecAndObsoleteWorkerCannotClobberNewerJob() throws {
        let p = fixture(), rasters = p.textRasters
        let first = try XCTUnwrap(p.views[2]), next = try XCTUnwrap(p.views[3])
        let cold = first.paragraphSpec()
        XCTAssertEqual(cold.runs[0].decorationSpec.own, DecorationStroke())
        XCTAssertTrue(cold.runs[0].decorationSpec.isDefault)

        // Invalidating clears cachedTextSpec while keeping cachedSpecTemplate.
        let current = try paint(next, with: rasters)
        first.invalidateText()
        let templated = first.paragraphSpec()
        XCTAssertEqual(templated, cold, "template fast path must preserve default own stroke with boxId == 0")
        XCTAssertEqual(templated.runs[0].decorationSpec.own.boxId, 0)
        XCTAssertEqual(templated.strut?.decorationSpec.own.boxId, 0)
        XCTAssertTrue(templated.runs[0].decorationSpec.isDefault)
        XCTAssertTrue(rasters.ensure(first, urgent: false))
        XCTAssertEqual(RegionTextExecutor.queue.operationCount, 0, "templated plain text hits the kept cache")
        XCTAssertTrue(first.textRaster === current)

        // Collapsible whitespace through the template matches cold CSS collapsing and shares pixels.
        first.dropTextRaster()
        first.props["text"] = "  Repeated   label  "
        first.invalidateText()
        XCTAssertEqual(first.paragraphSpec().runs[0].text, "Repeated label")
        XCTAssertEqual(first.paragraphSpec(), next.paragraphSpec())
        XCTAssertEqual(first.sourceOffset(0), 2)
        XCTAssertTrue(rasters.ensure(first, urgent: false))
        XCTAssertEqual(RegionTextExecutor.queue.operationCount, 0)
        XCTAssertTrue(first.textRaster === current)

        // Switching from a cold-templated collapsible string to uncollapsed text clears prior SourceMap edits.
        first.cachedSpecTemplate = nil
        first.invalidateText()
        XCTAssertEqual(first.sourceOffset(0), 2)
        XCTAssertNotNil(first.cachedSpecTemplate, "cold path populates template from collapsible plain text")
        first.props["text"] = "Repeated label"
        first.invalidateText()
        XCTAssertEqual(first.sourceOffset(0), 0)

        // Shadowed plain-text nodes skip template caching so empty vs. non-empty gatherShadows() promotion stays exact.
        p.apply(wireBatch([
            ["op": "style", "id": 3, "style": ["text_shadow": ["o": [2.0, 2.0], "b": 2.0, "c": [0.0, 0.0, 0.0, 255.0]]]],
        ]))
        next.props["text"] = ""
        next.invalidateText()
        let emptyShadow = next.paragraphSpec()
        XCTAssertNil(emptyShadow.shadow)
        XCTAssertNotNil(emptyShadow.runs[0].shadow)
        XCTAssertNotEqual(next.cachedSpecTemplate?.epoch, next.textStyleEpoch)
        next.props["text"] = "Repeated label"
        next.invalidateText()
        let promotedShadow = next.paragraphSpec()
        XCTAssertNotNil(promotedShadow.shadow)
        XCTAssertNil(promotedShadow.runs[0].shadow)
        XCTAssertNotEqual(next.cachedSpecTemplate?.epoch, next.textStyleEpoch)
        next.props["text"] = ""
        next.invalidateText()
        let clearedShadow = next.paragraphSpec()
        XCTAssertNil(clearedShadow.shadow)
        XCTAssertNotNil(clearedShadow.runs[0].shadow)

        // Custom decoration keeps its decorating box id across template reuse.
        p.apply(wireBatch([
            ["op": "style", "id": 2, "style": ["text_decoration_line": "underline", "text_decoration_style": "dotted"]],
        ]))
        let decoratedCold = first.paragraphSpec()
        XCTAssertEqual(decoratedCold.runs[0].decorationSpec.own.boxId, first.id)
        XCTAssertEqual(decoratedCold.strut?.decorationSpec.own.boxId, first.id)
        first.invalidateText()
        let decoratedTemplated = first.paragraphSpec()
        XCTAssertEqual(decoratedTemplated, decoratedCold)
        XCTAssertEqual(decoratedTemplated.runs[0].decorationSpec.own.boxId, first.id)

        // An obsolete worker finishing before a newer namespace's job cannot invalidate that newer job.
        p.stopPump()
        let engine = try XCTUnwrap(first.text)
        first.dropTextRaster()
        XCTAssertTrue(rasters.ensure(first, urgent: false))
        let staleOp = try XCTUnwrap(RegionTextExecutor.queue.operations.first)
        engine.install(nil)
        XCTAssertTrue(rasters.ensure(first, urgent: false))
        let ops = RegionTextExecutor.queue.operations
        XCTAssertEqual(ops.count, 2, "namespace change admits a fresh worker without dropping first")
        let freshOp = try XCTUnwrap(ops.first { $0 !== staleOp })
        freshOp.addDependency(staleOp)
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        RegionTextExecutor.queue.isSuspended = true
        XCTAssertNotNil(first.textRaster, "obsolete worker cannot invalidate the newer namespace's pending job")
        XCTAssertTrue(first.textRasterReady)
    }

    func testFontCatalogChangeAtSameWidthRebuildsCachedLayoutAndPresentedRaster() throws {
        let p = fixture(), rasters = p.textRasters
        let first = try XCTUnwrap(p.views[2]), next = try XCTUnwrap(p.views[3])
        p.apply(wireBatch([
            ["op": "style", "id": 2, "style": ["font_family": 8.0]],
            ["op": "style", "id": 3, "style": ["font_family": 8.0]],
        ]))
        p.stopPump()
        let engine = try XCTUnwrap(first.text)
        engine.installPictureFonts([[(false, "monospace")]])

        // Queue a worker under monospace first so `first` misses `kept` and caches `cachedTextLayout` at this width.
        first.dropTextRaster()
        XCTAssertTrue(rasters.ensure(first, urgent: false))
        XCTAssertTrue(first.textLayoutValid)
        let staleOp = try XCTUnwrap(RegionTextExecutor.queue.operations.first)

        // Present `next` under monospace so we can also check `needsTextRaster` across a namespace change.
        let monoPixels = pixels(try paint(next, with: rasters))
        XCTAssertFalse(next.needsTextRaster)

        // Switch stack 8 to serif without invalidating `first` or changing its width.
        engine.installPictureFonts([[(false, "serif")]])
        XCTAssertTrue(next.needsTextRaster, "a presented raster in an obsolete namespace still owes pixels")
        XCTAssertTrue(rasters.ensure(first, urgent: false))
        let ops = RegionTextExecutor.queue.operations
        XCTAssertEqual(ops.count, 2, "font change at the same width admits a fresh worker")
        let freshOp = try XCTUnwrap(ops.first { $0 !== staleOp })
        freshOp.addDependency(staleOp)
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        RegionTextExecutor.queue.isSuspended = true

        let rendered = try XCTUnwrap(first.textRaster)
        let renderedPixels = pixels(rendered)
        let reference = TextRasterizer()
        next.dropTextRaster()
        next.cachedTextLayout = nil
        let serifPixels = pixels(try paint(next, with: reference))
        XCTAssertNotEqual(monoPixels, serifPixels, "fixture must compare visibly different fonts")
        XCTAssertEqual(renderedPixels, serifPixels, "new worker must render the new font, not stale cachedTextLayout")

        // The pixels cached under the new namespace must also be the new font.
        next.dropTextRaster()
        XCTAssertTrue(rasters.ensure(next, urgent: false))
        XCTAssertEqual(RegionTextExecutor.queue.operationCount, 0)
        XCTAssertTrue(next.textRaster === rendered)
    }

    /// A presenter's filtered boxes, recording the views whose pixels
    /// changed between batches.
    private final class FilteredBoxes: BoxFilterSet {
        var changes: [NSView] = []
        let isEmpty = false, drawing = false
        func add(_ view: NodeView, render: @escaping (Bool) -> Void) {}
        func remove(_ view: NodeView) {}
        func touched(_ view: NSView) {}
        func changed(_ view: NSView) { changes.append(view) }
        func landed(_ view: NodeView) {}
        func filtered(above view: NSView) -> Bool { false }
        func render() {}
        func reset() {}
        func told(_ node: NodeView) -> Bool { changes.contains { $0 === node } }
    }

    /// No paragraph keeps showing a namespace its engine has left
    /// (`TextNamespace`): the next text pass or batch draws each again, one
    /// AppKit draws as much as one whose raster had settled, so what shows
    /// follows the layout a click reads. A filtered box above one draws its
    /// picture again, as after a raster lands.
    func testEveryParagraphDrawsAgainInANewTextNamespace() throws {
        let boxes = FilteredBoxes(), make = BoxFilterLink.makeSet
        BoxFilterLink.makeSet = { boxes }
        defer { BoxFilterLink.makeSet = make }
        let p = fixture()
        let rastered = try XCTUnwrap(p.views[2]), drawn = try XCTUnwrap(p.views[3])
        let size = rastered.frame.size
        p.apply(wireBatch([
            ["op": "frame", "id": 2, "x": 0.0, "y": 20.0, "w": Double(size.width), "h": Double(size.height)],
            ["op": "frame", "id": 3, "x": 0.0, "y": 120.0, "w": 20.0, "h": 20.0],
        ]))
        p.stopPump()
        XCTAssertTrue(p.textIsVisible(rastered) && p.textIsVisible(drawn))
        XCTAssertFalse(drawn.canRasterText, "AppKit draws the small paragraph")
        XCTAssertTrue(p.textRasters.ensure(rastered, urgent: true))
        let engine = try XCTUnwrap(rastered.text)
        // The namespace of the layout AppKit last drew the small paragraph with.
        func drawnIn() -> Int? { drawn.displayIfNeeded(); return drawn.cachedTextLayout?.namespace }
        XCTAssertEqual(drawnIn(), engine.namespace)

        boxes.changes = []
        engine.installPictureFonts([[(false, "monospace")]])
        p.refreshVisibleText()
        XCTAssertTrue(boxes.told(drawn), "a filtered box above it draws it again")
        XCTAssertEqual(drawnIn(), engine.namespace, "a text pass draws the paragraph AppKit draws again")
        XCTAssertEqual(rastered.textRasterNamespace, engine.namespace, "and asks for the settled raster again")

        boxes.changes = []
        engine.installPictureFonts([[(false, "serif")]])
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 2000.0]]))
        XCTAssertTrue(boxes.told(drawn))
        XCTAssertEqual(drawnIn(), engine.namespace, "so does a batch")
    }

    /// A plan's commit replaces the session's engine and keeps its nodes. A
    /// fresh engine never takes its predecessor's namespace, so the released
    /// engine's late worker cannot take the replacement's job for its own.
    func testAReleasedEnginesWorkerCannotClobberItsReplacementsJob() throws {
        let p = fixture(), rasters = p.textRasters
        let first = try XCTUnwrap(p.views[2])
        var old: TextEngine? = TextEngine(resolve: { _ in nil })
        let replacement = TextEngine(resolve: { _ in nil })
        XCTAssertNotEqual(old?.namespace, replacement.namespace, "two fresh engines have their own namespaces")
        session.core.measure(with: try XCTUnwrap(old))
        session.text = try XCTUnwrap(old)
        weak let released = old
        old = nil
        first.dropTextRaster()
        XCTAssertTrue(rasters.ensure(first, urgent: false))
        let staleOp = try XCTUnwrap(RegionTextExecutor.queue.operations.first)

        session.core.measure(with: replacement)
        session.text = replacement
        XCTAssertNil(released, "a queued worker does not keep the replaced engine")
        XCTAssertTrue(rasters.ensure(first, urgent: false))
        let ops = RegionTextExecutor.queue.operations
        XCTAssertEqual(ops.count, 2, "the replacement's namespace admits its own worker")
        let freshOp = try XCTUnwrap(ops.first { $0 !== staleOp })
        freshOp.addDependency(staleOp)
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        RegionTextExecutor.queue.isSuspended = true
        // Read behind both completions on the main queue: a display pass
        // after them would ask again and find the replacement's kept pixels.
        var shown: (raster: Bool, ready: Bool, namespace: Int?)?
        DispatchQueue.main.async { shown = (first.textRaster != nil, first.textRasterReady, first.textRasterNamespace) }
        waitFor("the workers' completions") { shown != nil }
        XCTAssertEqual(shown?.raster, true, "the released engine's worker leaves the replacement's job alone")
        XCTAssertEqual(shown?.ready, true)
        XCTAssertEqual(shown?.namespace, replacement.namespace)
    }

    func testVisibleReplacementCanReusePixelsWhileWorkersAreBusy() throws {
        let p = fixture(), rasters = TextRasterizer()
        let first = try XCTUnwrap(p.views[2]), next = try XCTUnwrap(p.views[3])
        let original = first.paragraphSpec()
        let image = try paint(first, with: rasters)
        var changed = original; changed.runs[0].text = "Another label"
        _ = try paint(next, with: rasters, spec: changed)
        first.dropTextRaster()
        changed.runs[0].text = "Busy worker"
        first.cachedTextSpec = changed
        XCTAssertTrue(rasters.ensure(first, urgent: false))
        next.cachedTextSpec = original
        next.textRasterKey = nil
        next.frame.origin.y = 80
        next.textRasterGeometryChanged()
        let queued = RegionTextExecutor.queue.operationCount
        XCTAssertFalse(rasters.replaceVisible([next], wait: 0))
        XCTAssertTrue(next.textRaster === image)
        XCTAssertTrue(next.textRasterReady)
        XCTAssertEqual(RegionTextExecutor.queue.operationCount, queued)
    }

    func testKeptSurfacesEvictColdEntriesAndRetainFrequentlyUsedOnes() throws {
        let p = fixture(), rasters = TextRasterizer()
        let node = try XCTUnwrap(p.views[2]), hot = try XCTUnwrap(p.views[3])
        let original = node.paragraphSpec()
        let hotPixels = try paint(hot, with: rasters)
        var coldSpec = original; coldSpec.runs[0].text = "Cold label"
        _ = try paint(node, with: rasters, spec: coldSpec)
        var total = 0
        for i in 0..<128 {
            var spec = original; spec.runs[0].text = "Unique label \(i)"
            total += try paint(node, with: rasters, spec: spec).allocationSize
            hot.dropTextRaster()
            XCTAssertTrue(rasters.ensure(hot, urgent: false))
            XCTAssertTrue(hot.textRaster === hotPixels)
        }
        XCTAssertGreaterThan(total, 4 * 1024 * 1024)
        node.dropTextRaster(); node.cachedTextSpec = coldSpec
        XCTAssertTrue(rasters.ensure(node, urgent: false))
        XCTAssertFalse(node.textRasterReady, "the cold entry was evicted")
        hot.frame.origin.y = 40
        hot.presentTextRaster()
        XCTAssertTrue(hot.layer?.contents as? IOSurface === hotPixels, "eviction cannot mutate live pixels")
    }

    func testLargeRastersAndLongKeysAreNotKeptAndSmallTextStillDraws() throws {
        let p = fixture(), rasters = TextRasterizer()
        let node = try XCTUnwrap(p.views[2])
        let spec = node.paragraphSpec(), size = node.frame.size
        node.frame.size.height *= 16
        let large = try paint(node, with: rasters)
        XCTAssertGreaterThan(large.allocationSize, 256 * 1024)
        XCTAssertFalse(try paint(node, with: rasters) === large)
        node.frame.size = size
        var long = spec
        long.runs[0].text = String(repeating: "word ", count: 60_000)
        long.lineClamp = 1
        let clipped = try paint(node, with: rasters, spec: long)
        XCTAssertFalse(try paint(node, with: rasters, spec: long) === clipped, "the key's text counts too")
        node.dropTextRaster(); node.cachedTextSpec = spec
        node.frame.size = CGSize(width: 20, height: 20)
        XCTAssertTrue(node.textIsSmall)
        XCTAssertFalse(node.canRasterText)
        XCTAssertTrue(rasters.ensure(node, urgent: true))
        XCTAssertNil(node.textRaster)
    }

    func testScrollingRepeatedLabelsReusesPixelsWithoutQueuingRasters() throws {
        let p = fixture()
        let size = try XCTUnwrap(p.views[2]).bounds.size
        let ids = Array(10..<110), step = size.height + 10
        let rows: [[String: Any]] = ids.enumerated().flatMap { index, id in [
            ["op": "create", "id": id, "kind": "text",
             "props": ["text": index % 2 == 0 ? "Repeated label" : "Another label"],
             "style": ["text_color": [0.0, 0, 0, 255]]],
            ["op": "frame", "id": id, "x": 0.0, "y": Double(index) * Double(step),
             "w": Double(size.width), "h": Double(size.height)],
        ] }
        p.apply(wireBatch([
            ["op": "create", "id": 4, "kind": "list", "style": ["overflow_y": "scroll"]],
        ] + rows + [
            ["op": "children", "id": 4, "ids": ids],
            ["op": "children", "id": 1, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 380.0, "h": 280.0],
        ]))
        let rasters = p.textRasters
        let nodes = try ids.map { try XCTUnwrap(p.views[UInt32($0)]) }
        let references = try nodes.prefix(2).map { try paint($0, with: rasters) }
        let expected = references.map(pixels)
        XCTAssertTrue(expected.allSatisfy { CapturePixels.hasPaint($0) })
        let queued = RegionTextExecutor.queue.operationCount
        let scroll = try XCTUnwrap(p.views[4]?.scroll)
        var reused = 0
        for (index, node) in nodes.enumerated().dropFirst(2) {
            scroll.contentView.scroll(to: CGPoint(x: 0, y: CGFloat(index) * step))
            scroll.reflectScrolledClipView(scroll.contentView)
            XCTAssertTrue(rasters.ensure(node, urgent: false))
            let surface = try XCTUnwrap(node.textRaster)
            if surface === references[index % 2] { reused += 1 }
            node.presentTextRaster()
            let shown = node.textRasterOverflowLayer?.contents ?? node.layer?.contents
            XCTAssertTrue(shown as? IOSurface === surface)
            XCTAssertEqual(pixels(surface), expected[index % 2])
        }
        XCTAssertEqual(reused, 98, "only the first two labels need rasterization")
        XCTAssertEqual(RegionTextExecutor.queue.operationCount, queued, "cache hits submit no worker jobs")
        XCTAssertGreaterThan(scroll.contentView.bounds.minY, 0)
    }

    func testSmallPlainSDRTextSkipsParagraphSpecWhileHDRTextComputesHeadroom() throws {
        let p = fixture()
        let node = try XCTUnwrap(p.views[2])
        node.dropTextRaster()
        node.invalidateText()
        node.frame.size = CGSize(width: 20, height: 20)
        XCTAssertNil(node.cachedTextSpec)
        XCTAssertTrue(node.textIsSmall)
        XCTAssertFalse(node.wantsUpdateLayer)
        XCTAssertNil(node.cachedTextSpec, "plain SDR textIsSmall skips building paragraphSpec()")

        // Applying an HDR wide color clears cached headroom and promotes the label out of textIsSmall.
        p.apply(wireBatch([[
            "op": "style", "id": 2,
            "style": ["text_color": ["c": [255.0, 255.0, 255.0, 255.0],
                                     "cs": [["s": "srgb-linear", "v": [2.0, 2.0, 2.0, 1.0]]]]],
        ]]))
        XCTAssertGreaterThan(node.paragraphHeadroom(drawing: true), 1)
        XCTAssertFalse(node.textIsSmall)
        XCTAssertTrue(node.canRasterText)
    }
}
#endif
