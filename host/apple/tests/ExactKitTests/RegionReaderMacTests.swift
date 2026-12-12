#if os(macOS)
import AppKit
import IOSurface
import XCTest
@testable import ExactKit
@testable import ExactContentRegions

extension TextMetricsTests {
    /// A virtualized list that rebinds a retiring row to another item keeps its
    /// views and kernel nodes (`RenewMac.swift`, LLP 1078). When both items hold
    /// reader-sized paragraphs, `renew` must discard the previous item's pixels
    /// and accepted geometry so the old item never shows while the replacement
    /// worker is held.
    func testRenewedListRowDiscardsPreviousReaderPixelsAndGeometryWhileReplacementWaits() throws {
        let firstText = String(repeating: "Alpha reader item words ", count: 2800)
        let secondText = String(repeating: "Omega replacement paragraph text ", count: 2200)
        XCTAssertGreaterThan(firstText.utf8.count, 65536)
        XCTAssertGreaterThan(secondText.utf8.count, 65536)
        let source = """
        component App
          state items = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19]
          view
            column width="100%" height="100%"
              list appearance="none" virtualized=true estimated-item-height=300 flex=1 min-height=0 width="100%" testId="rows"
                for item in items key=`k${item}`
                  box width="100%" height=300 overflow="hidden"
                    text (item == 0 ? "\(firstText)" : "\(secondText)") testId=`reader-${item}`
        """
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "reader-row-reuse")
        session.runtime.useRowReuse(true)
        session.presenter.tables.painted = true
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400),
                              styleMask: [], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = session.presenter.viewport
        defer {
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
            waitForMainQueue()
            session.destroy()
            window.close()
        }
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 600, height: 400)).error)
        let presenter = session.presenter
        func settle() {
            for _ in 0..<4 {
                presenter.settlePump()
                session.drainFill()
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.002))
            }
            window.layoutIfNeeded()
        }
        settle()
        let list = try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == "rows" })
        let clip = try XCTUnwrap(list.scroll?.contentView)
        let document = try XCTUnwrap(list.scroll?.documentView)
        func scroll(to y: CGFloat) {
            clip.scroll(to: NSPoint(x: 0, y: y))
            list.scroll?.reflectScrolledClipView(clip)
            settle()
        }
        let node = try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == "reader-0" })
        let reader = try XCTUnwrap(session.text.readerParagraphs[node.id])
        presenter.refreshVisibleText()
        waitFor("the first reader item publishes pixels") {
            reader.settled != nil && reader.hasPixels
        }
        let firstSHA = try XCTUnwrap(reader.accepted?.metadata.sourceSHA256)
        let firstAcceptedHeight = try XCTUnwrap(reader.accepted?.metadata.height)
        let firstIndex = reader.index, firstGeneration = reader.generation
        XCTAssertNotNil(node.layer?.sublayers?.first { $0.contents is IOSurface })

        // Hold the replacement worker while scrolling until item 0's row leaves
        // the window and is rebound to a later item holding `secondText`.
        RegionTextExecutor.queue.isSuspended = true
        for y in stride(from: CGFloat(300), through: 5400, by: 300) {
            scroll(to: y)
            if node.renewals > 0 { break }
        }
        XCTAssertGreaterThan(node.renewals, 0, "virtualized list rebound item 0's row view")
        XCTAssertNotEqual(node.props["testId"], "reader-0", "the renewed view now represents a different item")
        let reboundReader = try XCTUnwrap(session.text.readerParagraphs[node.id])
        XCTAssertEqual(reboundReader.index, firstIndex)
        XCTAssertEqual(reboundReader.generation, firstGeneration)
        XCTAssertNil(reboundReader.accepted, "renew discards the previous item's accepted geometry")
        XCTAssertNil(reboundReader.settled)
        XCTAssertNil(reboundReader.raster, "renew discards the previous item's displayed pixels")
        XCTAssertFalse(reboundReader.hasPixels)
        XCTAssertFalse(node.wantsUpdateLayer)
        XCTAssertNil(node.layer?.sublayers?.first { $0.contents is IOSurface },
                     "the previous item's IOSurface layer must be removed on renew")
        let contentWidth = node.contentBox().width
        let provisional = reboundReader.metrics(width: contentWidth)
        XCTAssertEqual(provisional.baseline, -2)
        XCTAssertNotEqual(CGFloat(provisional.height), firstAcceptedHeight, accuracy: 1,
                          "the replacement item must have a distinct estimated height from the previous item")
        XCTAssertEqual(node.frame.height, CGFloat(provisional.height), accuracy: 1,
                       "a renewed reader's provisional frame must use the replacement item's estimate, not the previous item's accepted height")

        // Ensure the rebound row is visible, then release the worker so the second item publishes.
        let frame = node.convert(node.bounds, to: document)
        scroll(to: frame.minY)
        RegionTextExecutor.queue.isSuspended = false
        waitFor("the replacement reader item publishes pixels") {
            reboundReader.settled != nil && reboundReader.hasPixels
        }
        XCTAssertNotEqual(reboundReader.accepted?.metadata.sourceSHA256, firstSHA)
        XCTAssertEqual(reboundReader.raster?.request.publication, reboundReader.accepted?.id)
        XCTAssertNotNil(node.layer?.sublayers?.first { $0.contents is IOSurface })
        XCTAssertEqual(node.frame.height, try XCTUnwrap(reboundReader.accepted?.metadata.height), accuracy: 1)
    }

    /// Changing a reader's text at the same width records the viewport offset
    /// when computing its scroll anchor (`candidateTop`). If the user scrolls
    /// before the replacement raster publishes, the stale anchor must be
    /// discarded and pixels requested for the current viewport rather than
    /// jumping scroll back.
    func testReaderUpdateDiscardsStaleScrollAnchorWhenViewportMovesBeforeRasterPublishes() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "reader-stale-anchor")
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400),
                              styleMask: [], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = session.presenter.viewport
        defer {
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
            waitForMainQueue()
            window.close(); session.destroy()
        }
        let firstText = String(repeating: "Initial scrolled reader paragraph ", count: 2600)
        let secondText = String(repeating: "Revised scrolled reader words ", count: 2600)
        let thirdText = String(repeating: "Third scrolled reader paragraph ", count: 2600)
        XCTAssertGreaterThan(firstText.utf8.count, 65536)
        XCTAssertGreaterThan(secondText.utf8.count, 65536)
        XCTAssertGreaterThan(thirdText.utf8.count, 65536)
        let source = """
        component App
          state version = 0
          state spacer = 0
          action next
            version = version + 1
          action pad
            spacer = 600
          view
            column width="100%"
              button "Next" press=next testId="next"
              button "Pad" press=pad testId="pad"
              box height=spacer width="100%"
              text (version == 0 ? "\(firstText)" : (version == 1 ? "\(secondText)" : "\(thirdText)")) testId="paragraph"
        """
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 600, height: 400)).error)
        let p = session.presenter
        let nextButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "next" })
        let padButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "pad" })
        let node = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "paragraph" })
        let reader = try XCTUnwrap(session.text.readerParagraphs[node.id])
        let scroll = try XCTUnwrap(node.enclosingScrollView)
        func scrollTo(_ y: CGFloat, refresh: Bool = true) {
            scroll.contentView.scroll(to: CGPoint(x: 0, y: y))
            scroll.reflectScrolledClipView(scroll.contentView)
            if refresh { p.refreshVisibleText() }
        }

        // Settle at scroll 900 (inside the paragraph).
        scrollTo(900)
        waitFor("initial reader settles at scroll 900") {
            reader.settled != nil && reader.hasPixels
        }
        let firstSHA = try XCTUnwrap(reader.accepted?.metadata.sourceSHA256)

        // Update text at the same width, run shaping while holding the follow-up raster worker.
        RegionTextExecutor.queue.isSuspended = true
        p.press(nextButton.id)
        p.refreshVisibleText()
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        RegionTextExecutor.queue.isSuspended = true
        waitForMainQueue()
        XCTAssertNil(reader.settled, "shaping completed on main; raster worker is still suspended")

        // Scroll to 0 (paragraph stays visible at its top) before the raster worker runs.
        scrollTo(0, refresh: false)
        RegionTextExecutor.queue.isSuspended = false
        waitFor("replacement publishes for the current viewport at scroll 0") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 != firstSHA
        }
        XCTAssertEqual(scroll.contentView.bounds.minY, 0, accuracy: 1,
                       "publishing after a newer scroll must not move the viewport back to 900")
        let rasterAtZero = try XCTUnwrap(reader.raster?.request)
        let visibleTopAtZero = max(0, p.textScrollportRect(node).minY - node.contentBox().minY)
        XCTAssertLessThanOrEqual(rasterAtZero.scroll.y, visibleTopAtZero)
        XCTAssertGreaterThanOrEqual(rasterAtZero.scroll.y + rasterAtZero.size.height,
                                    visibleTopAtZero + p.textScrollportRect(node).height)

        // Also check when scrolling to 0 moves the paragraph completely offscreen.
        let secondSHA = try XCTUnwrap(reader.accepted?.metadata.sourceSHA256)
        p.press(padButton.id)
        scrollTo(900)
        waitFor("padded reader settles at scroll 900") {
            reader.settled != nil && reader.hasPixels
        }
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        RegionTextExecutor.queue.isSuspended = true
        p.press(nextButton.id)
        p.refreshVisibleText()
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        RegionTextExecutor.queue.isSuspended = true
        waitForMainQueue()
        scrollTo(0)
        XCTAssertTrue(p.textScrollportRect(node).isEmpty, "scrolling to 0 moved the padded paragraph offscreen")
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        XCTAssertEqual(scroll.contentView.bounds.minY, 0, accuracy: 1,
                       "an offscreen reader whose anchor went stale must not jump scroll back to 900")
        XCTAssertNil(reader.settled, "offscreen candidate stays pending until scrolled back into view")
        scrollTo(700)
        waitFor("scrolling back onto the padded paragraph publishes its replacement") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 != secondSHA
        }
        XCTAssertEqual(scroll.contentView.bounds.minY, 700, accuracy: 1)
    }

    /// Scrolling a settled reader offscreen, changing its text at the same
    /// width, letting shaping finish while offscreen, and scrolling back must
    /// request pixels at the current visible position instead of anchoring to
    /// an empty viewport intersection (`minY == .infinity`).
    func testOffscreenReaderTextChangeAtSameWidthPublishesWhenScrolledBack() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "reader-offscreen-anchor")
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400),
                              styleMask: [], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = session.presenter.viewport
        defer {
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
            waitForMainQueue()
            window.close(); session.destroy()
        }
        let firstText = String(repeating: "Initial offscreen reader text ", count: 2600)
        let secondText = String(repeating: "Updated offscreen reader words ", count: 2600)
        let thirdText = String(repeating: "Third offscreen reader paragraph ", count: 2600)
        XCTAssertGreaterThan(firstText.utf8.count, 65536)
        XCTAssertGreaterThan(secondText.utf8.count, 65536)
        XCTAssertGreaterThan(thirdText.utf8.count, 65536)
        let source = """
        component App
          state version = 0
          action next
            version = version + 1
          view
            column width="100%"
              button "Next" press=next testId="next"
              box height=600 width="100%"
              text (version == 0 ? "\(firstText)" : (version == 1 ? "\(secondText)" : "\(thirdText)")) testId="paragraph"
        """
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 600, height: 400)).error)
        let p = session.presenter
        let nextButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "next" })
        let node = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "paragraph" })
        let reader = try XCTUnwrap(session.text.readerParagraphs[node.id])
        let scroll = try XCTUnwrap(node.enclosingScrollView)
        func scrollTo(_ y: CGFloat) {
            scroll.contentView.scroll(to: CGPoint(x: 0, y: y))
            scroll.reflectScrolledClipView(scroll.contentView)
            p.refreshVisibleText()
        }

        // Scroll the reader into view and let it settle.
        scrollTo(700)
        XCTAssertFalse(p.textScrollportRect(node).isEmpty)
        waitFor("the initial reader text settles") {
            reader.settled != nil && reader.hasPixels
        }
        let initialSHA = try XCTUnwrap(reader.accepted?.metadata.sourceSHA256)

        // Scroll just offscreen (within `textRasterReach`), change text at the same width,
        // and let shaping complete while the viewport intersection is empty.
        scrollTo(0)
        XCTAssertTrue(p.textScrollportRect(node).isEmpty, "the reader is offscreen below the viewport")
        p.press(nextButton.id)
        p.refreshVisibleText()
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        XCTAssertNil(reader.settled, "shaping finished offscreen; pixels wait until visible")
        XCTAssertTrue(reader.diagnostics["failure"] is NSNull)

        // Scroll back onto the reader: it must request pixels at the visible scroll position
        // rather than failing with a non-finite anchored offset.
        scrollTo(900)
        XCTAssertFalse(p.textScrollportRect(node).isEmpty)
        waitFor("the updated reader publishes pixels once scrolled back") {
            reader.settled != nil && reader.hasPixels
        }
        XCTAssertTrue(reader.diagnostics["failure"] is NSNull)
        let secondSHA = try XCTUnwrap(reader.accepted?.metadata.sourceSHA256)
        XCTAssertNotEqual(secondSHA, initialSHA)
        let rasterRequest = try XCTUnwrap(reader.raster?.request)
        let visibleTop = max(0, p.textScrollportRect(node).minY - node.contentBox().minY)
        XCTAssertLessThanOrEqual(rasterRequest.scroll.y, visibleTop)
        XCTAssertGreaterThanOrEqual(rasterRequest.scroll.y + rasterRequest.size.height,
                                    visibleTop + p.textScrollportRect(node).height)

        // When the paragraph starts below the viewport's top edge (visible in the
        // lower part of the viewport), updating its text must not anchor to its top
        // and jump the scroll position past the spacer above it.
        let topBefore = node.convert(.zero, to: scroll.documentView).y - 100
        XCTAssertGreaterThan(topBefore, 0)
        scrollTo(topBefore)
        XCTAssertFalse(p.textScrollportRect(node).isEmpty)
        p.press(nextButton.id)
        p.refreshVisibleText()
        waitFor("the third reader text settles without jumping scroll") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 != secondSHA
        }
        XCTAssertEqual(scroll.contentView.bounds.minY, topBefore, accuracy: 1,
                       "a paragraph below the viewport's top edge must not jump scroll when updated")

        // When scrolled partway into the paragraph, the viewport's top edge lies
        // inside its text, so a width change still anchors that top line.
        let scrolledInside = node.convert(.zero, to: scroll.documentView).y + 600
        scrollTo(scrolledInside)
        session.resize(CGSize(width: 420, height: 400))
        p.refreshVisibleText()
        waitFor("the reader anchors its top visible line across a width change") {
            reader.settled?.metadata.offeredWidth == 420 && reader.hasPixels
        }
        XCTAssertTrue(reader.diagnostics["failure"] is NSNull)
        XCTAssertGreaterThan(scroll.contentView.bounds.minY, scrolledInside,
                             "narrowing a paragraph scrolled partway moves scroll down to follow the anchored line")
    }

    /// Changing a settled reader paragraph to `visibility: hidden` (or
    /// `collapse`) while its replacement worker is held must retire its
    /// displayed `ink` sublayer and pixels immediately and keep `present(in:)`
    /// and `draw` from showing stale glyphs or a loading label while hidden.
    func testVisibilityHiddenRetiresReaderPixelsImmediatelyWhileReplacementWaits() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "reader-visibility-hidden")
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400),
                              styleMask: [], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = session.presenter.viewport
        defer {
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
            waitForMainQueue()
            window.close(); session.destroy()
        }
        let body = String(repeating: "Hidden visibility reader words ", count: 2600)
        XCTAssertGreaterThan(body.utf8.count, 65536)
        let source = """
        component App
          state vis = "visible"
          action hide
            vis = "hidden"
          action collapse
            vis = "collapse"
          action show
            vis = "visible"
          view
            column width="100%" background-color="#ffffff"
              row height=36
                button "Hide" press=hide testId="hide"
                button "Collapse" press=collapse testId="collapse"
                button "Show" press=show testId="show"
              text "\(body)" visibility=vis color="#000000" testId="paragraph"
        """
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 600, height: 400)).error)
        let p = session.presenter
        let hideButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "hide" })
        let collapseButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "collapse" })
        let showButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "show" })
        let node = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "paragraph" })
        let reader = try XCTUnwrap(session.text.readerParagraphs[node.id])

        func hasDarkInkInParagraph() throws -> Bool {
            let rep = try XCTUnwrap(Capture.picture(of: p.viewport, scale: 1))
            let rect = node.convert(node.bounds, to: p.viewport).intersection(p.viewport.bounds)
            let minX = max(0, Int(rect.minX.rounded(.up)) + 4)
            let maxX = min(rep.pixelsWide - 1, Int(rect.maxX.rounded(.down)) - 4)
            let minY = max(0, Int(rect.minY.rounded(.up)) + 4)
            let maxY = min(rep.pixelsHigh - 1, Int(rect.maxY.rounded(.down)) - 4)
            guard minX <= maxX, minY <= maxY else { return false }
            for y in stride(from: minY, through: maxY, by: 2) {
                for x in stride(from: minX, through: maxX, by: 2) {
                    if let c = rep.sRGBColorAt(x: x, y: y), c.redComponent < 0.7 || c.greenComponent < 0.7 || c.blueComponent < 0.7 {
                        return true
                    }
                }
            }
            return false
        }

        p.refreshVisibleText()
        waitFor("the visible reader settles and paints pixels") {
            reader.settled != nil && reader.hasPixels
        }
        let settledHeight = try XCTUnwrap(reader.accepted?.metadata.height)
        XCTAssertNotNil(node.layer?.sublayers?.first { $0.contents is IOSurface })
        XCTAssertTrue(try hasDarkInkInParagraph(), "visible reader draws dark ink")

        // Hold the replacement worker and switch to `visibility: hidden`.
        RegionTextExecutor.queue.isSuspended = true
        p.press(hideButton.id)
        XCTAssertTrue(node.cssVisibilityHidden)
        XCTAssertEqual(node.frame.height, settledHeight, accuracy: 1,
                       "visibility: hidden keeps the paragraph's layout box")
        XCTAssertFalse(reader.hasPixels, "hiding retires the reader's displayed pixels immediately")
        XCTAssertNil(reader.raster)
        XCTAssertNil(node.layer?.sublayers?.first { $0.contents is IOSurface },
                     "hiding removes the reader's ink sublayer immediately")
        XCTAssertFalse(reader.present(in: node),
                       "present(in:) must not reattach a hidden reader's raster")
        p.refreshVisibleText()
        node.displayIfNeeded()
        XCTAssertNil(node.layer?.sublayers?.first { $0.contents is IOSurface })
        XCTAssertFalse(try hasDarkInkInParagraph(),
                       "hidden reader paints neither stale glyphs nor a loading placeholder while held")

        // Release the worker while still hidden: geometry settles, no ink appears.
        RegionTextExecutor.queue.isSuspended = false
        waitFor("the hidden reader settles without attaching ink") {
            reader.settled != nil
        }
        XCTAssertFalse(reader.present(in: node),
                       "present(in:) must not attach an ink sublayer while visibility: hidden")
        XCTAssertNil(node.layer?.sublayers?.first { $0.contents is IOSurface })
        XCTAssertFalse(try hasDarkInkInParagraph(),
                       "settled hidden reader still paints no glyphs")

        // Restore `visibility: visible`: pixels publish and paint again.
        p.press(showButton.id)
        p.refreshVisibleText()
        waitFor("the restored visible reader publishes pixels") {
            reader.settled != nil && reader.hasPixels && node.layer?.sublayers?.first { $0.contents is IOSurface } != nil
        }
        XCTAssertTrue(try hasDarkInkInParagraph(), "restored visible reader draws dark ink again")

        // `visibility: collapse` suppresses paint the same way while its worker is held.
        RegionTextExecutor.queue.isSuspended = true
        p.press(collapseButton.id)
        XCTAssertTrue(node.cssVisibilityHidden)
        XCTAssertFalse(reader.hasPixels)
        XCTAssertNil(node.layer?.sublayers?.first { $0.contents is IOSurface })
        XCTAssertFalse(reader.present(in: node))
        XCTAssertFalse(try hasDarkInkInParagraph())
    }

    /// When a reader lives inside an inner scroller whose top is clipped by an
    /// outer scroller (e.g. inner origin 500 pt, outer clipping 200 pt ->
    /// visible document top 700 pt), publication must apply only the delta in
    /// the anchor's position to the inner scroll origin, and must discard the
    /// anchor if outer scrolling changes the visible top before publication.
    func testNestedReaderAppliesAnchorDeltaAndDiscardsOnOuterScroll() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "reader-nested-anchor")
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400),
                              styleMask: [], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = session.presenter.viewport
        defer {
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
            waitForMainQueue()
            window.close(); session.destroy()
        }
        let textA = String(repeating: "0000 1111 2222 3333 ", count: 3500)
        let textB = String(repeating: "1111 2222 3333 4444 ", count: 3500)
        let textC = String(repeating: "2222 3333 4444 5555 ", count: 3500)
        XCTAssertGreaterThan(textA.utf8.count, 65536)
        XCTAssertGreaterThan(textB.utf8.count, 65536)
        XCTAssertGreaterThan(textC.utf8.count, 65536)
        let source = """
        component App
          state version = 0
          state innerWidth = 560
          action next
            version = version + 1
          action narrow
            innerWidth = 380
          action widen
            innerWidth = 560
          view
            column width="100%"
              row height=40
                button "Next" press=next testId="next"
                button "Narrow" press=narrow testId="narrow"
                button "Widen" press=widen testId="widen"
              box width=innerWidth height=700 overflow-y="scroll" testId="inner"
                text (version == 0 ? "\(textA)" : (version == 1 ? "\(textB)" : "\(textC)")) font-family="monospace" testId="paragraph"
              box height=1200 width="100%"
        """
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 600, height: 400)).error)
        let p = session.presenter
        let nextButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "next" })
        let narrowButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "narrow" })
        let widenButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "widen" })
        let innerBox = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "inner" })
        let innerScroll = try XCTUnwrap(innerBox.scroll)
        let innerDoc = try XCTUnwrap(innerScroll.documentView)
        let outerScroll = p.viewport
        let node = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "paragraph" })
        let reader = try XCTUnwrap(session.text.readerParagraphs[node.id])

        func scrollOuter(_ y: CGFloat, refresh: Bool = true) {
            outerScroll.contentView.scroll(to: CGPoint(x: 0, y: y))
            outerScroll.reflectScrolledClipView(outerScroll.contentView)
            if refresh { p.refreshVisibleText() }
        }
        func scrollInner(_ y: CGFloat, refresh: Bool = true) {
            innerScroll.contentView.scroll(to: CGPoint(x: 0, y: y))
            innerScroll.reflectScrolledClipView(innerScroll.contentView)
            if refresh { p.refreshVisibleText() }
        }

        // Scroll outer so it clips the inner scroller's first 200 pt (40 pt header + 200 pt),
        // and scroll inner to 500 pt -> AppKit reports visible document top 700 pt.
        scrollOuter(240, refresh: false)
        scrollInner(500)
        waitFor("nested reader settles at inner 500, outer clip 200") {
            reader.settled != nil && reader.hasPixels
        }
        XCTAssertEqual(innerScroll.contentView.bounds.minY, 500, accuracy: 1)
        XCTAssertEqual(innerDoc.visibleRect.minY, 700, accuracy: 1)
        let sha0 = try XCTUnwrap(reader.accepted?.metadata.sourceSHA256)

        // 1. Same-width edit with identical line breaks: anchor delta is 0, so inner scroll stays at 500.
        p.press(nextButton.id)
        p.refreshVisibleText()
        waitFor("same-width identical-break edit publishes") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 != sha0
        }
        XCTAssertEqual(innerScroll.contentView.bounds.minY, 500, accuracy: 1,
                       "same-width edit with unchanged line breaks must not jump inner scroll from 500 to 700")
        XCTAssertEqual(innerDoc.visibleRect.minY, 700, accuracy: 1)

        // 2. Narrowing shifts the anchored line down by a positive delta: inner scroll moves by that delta only.
        let wideWidth = CGFloat(Float(node.contentBox().width))
        let beforeMeta = try XCTUnwrap(reader.accepted?.metadata)
        let oldTop = innerDoc.visibleRect.minY - node.convert(CGPoint(x: 0, y: node.contentBox().minY), to: innerDoc).y
        let oldLine = try XCTUnwrap(beforeMeta.lineIndex(at: oldTop))
        let anchorOffset = beforeMeta.lines[oldLine].range.location
        let beforeLineTop = oldLine == 0 ? 0 : beforeMeta.lineBottoms[oldLine - 1]
        p.press(narrowButton.id)
        let narrowWidth = CGFloat(Float(node.contentBox().width))
        XCTAssertLessThan(narrowWidth, wideWidth)
        p.refreshVisibleText()
        waitFor("narrowed nested reader publishes") {
            reader.settled?.metadata.offeredWidth == narrowWidth && reader.hasPixels
        }
        let afterMeta = try XCTUnwrap(reader.accepted?.metadata)
        var newLine = 0
        while newLine < afterMeta.lines.count && NSMaxRange(afterMeta.lines[newLine].range) <= anchorOffset {
            newLine += 1
        }
        let afterLineTop = newLine == 0 ? 0 : afterMeta.lineBottoms[min(newLine, afterMeta.lineBottoms.count) - 1]
        let expectedDelta = afterLineTop - beforeLineTop
        XCTAssertGreaterThan(expectedDelta, 100, "narrowing must shift the anchored line substantially")
        XCTAssertEqual(innerScroll.contentView.bounds.minY, 500 + expectedDelta, accuracy: 1,
                       "inner scroll must move by the anchor delta, not by delta plus outer clip inset")
        XCTAssertEqual(innerDoc.visibleRect.minY, 700 + expectedDelta, accuracy: 1)

        // 3. Outer scrolling changes the visible top while the replacement raster is held:
        //    the stale anchor must be discarded (leaving inner scroll unchanged) and pixels requested at the new visible top.
        scrollOuter(240, refresh: false)
        scrollInner(500)
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        waitFor("nested reader settles before outer-scroll test") {
            reader.settled?.metadata.offeredWidth == narrowWidth && reader.hasPixels
        }
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        XCTAssertEqual(innerScroll.contentView.bounds.minY, 500, accuracy: 1)
        XCTAssertEqual(innerDoc.visibleRect.minY, 700, accuracy: 1)

        RegionTextExecutor.queue.isSuspended = true
        p.press(widenButton.id)
        p.refreshVisibleText()
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        RegionTextExecutor.queue.isSuspended = true
        waitForMainQueue()
        XCTAssertEqual(reader.settled?.metadata.offeredWidth, narrowWidth,
                       "shaping at restored width completed; raster worker is still suspended")
        XCTAssertGreaterThan(RegionTextExecutor.queue.operationCount, 0,
                             "replacement raster job is queued and held on the suspended queue")

        // Move ONLY the outer scroller (removing its 200 pt clip while inner stays at 500).
        scrollOuter(40, refresh: false)
        XCTAssertEqual(innerScroll.contentView.bounds.minY, 500, accuracy: 1)
        XCTAssertEqual(innerDoc.visibleRect.minY, 500, accuracy: 1)
        RegionTextExecutor.queue.isSuspended = false
        waitFor("widened nested reader publishes after outer scroll") {
            reader.settled?.metadata.offeredWidth == wideWidth && reader.hasPixels
        }
        XCTAssertEqual(innerScroll.contentView.bounds.minY, 500, accuracy: 1,
                       "outer scrolling before publication must discard the stale anchor and leave inner scroll untouched")
        XCTAssertEqual(outerScroll.contentView.bounds.minY, 40, accuracy: 1)
        let publishedRaster = try XCTUnwrap(reader.raster?.request)
        let visibleTop = max(0, p.textScrollportRect(node).minY - node.contentBox().minY)
        XCTAssertLessThanOrEqual(publishedRaster.scroll.y, visibleTop)
        XCTAssertGreaterThanOrEqual(publishedRaster.scroll.y + publishedRaster.size.height,
                                    visibleTop + p.textScrollportRect(node).height)

        // 4. Outer scrolling moves the nested reader completely offscreen while raster is held:
        //    discard the anchor, do not move inner scroll, and stay pending until scrolled back.
        scrollOuter(240, refresh: false)
        scrollInner(500)
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        let shaBeforeOffscreen = try XCTUnwrap(reader.accepted?.metadata.sourceSHA256)
        RegionTextExecutor.queue.isSuspended = true
        p.press(nextButton.id)
        p.refreshVisibleText()
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        RegionTextExecutor.queue.isSuspended = true
        waitForMainQueue()
        XCTAssertNil(reader.settled, "shaping completed on main; raster worker is still suspended")
        XCTAssertGreaterThan(RegionTextExecutor.queue.operationCount, 0)
        scrollOuter(900)
        XCTAssertTrue(p.textScrollportRect(node).isEmpty, "outer scroll moved the nested reader offscreen")
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        XCTAssertEqual(innerScroll.contentView.bounds.minY, 500, accuracy: 1)
        XCTAssertNil(reader.settled, "offscreen nested reader stays pending until outer scroll brings it back")
        scrollOuter(240)
        waitFor("scrolling outer back into view publishes the nested reader") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 != shaBeforeOffscreen
        }
        XCTAssertEqual(innerScroll.contentView.bounds.minY, 500, accuracy: 1)
    }

    /// Hiding an inline span inside a visible Mac reader paragraph while the
    /// replacement worker is held must immediately retire the displayed `ink`
    /// layer and pixels (keeping layout metrics) so hidden glyphs never linger
    /// on screen. Editing a visible sibling while a span is already hidden
    /// keeps the displayed pixels until the replacement publishes.
    func testHidingInlineSpanInVisibleReaderRetiresPixelsImmediatelyWhileKeepingMetrics() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "reader-inline-visibility")
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400),
                              styleMask: [], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = session.presenter.viewport
        defer {
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
            waitForMainQueue()
            window.close(); session.destroy()
        }
        let secret = String(repeating: "SECRET ", count: 60)
        let tail = String(repeating: "Visible reader paragraph words ", count: 2400)
        XCTAssertGreaterThan(tail.utf8.count, 65536)
        let source = """
        component App
          state spanVis = "visible"
          state lead = "Leading visible words "
          state extraHidden = false
          action hideSpan
            spanVis = "hidden"
          action collapseSpan
            spanVis = "collapse"
          action showSpan
            spanVis = "visible"
          action editLead
            lead = "Updated visible words "
          action appendHidden
            extraHidden = true
          view
            column width="100%" background-color="#ffffff"
              row height=36
                button "Hide" press=hideSpan testId="hide"
                button "Collapse" press=collapseSpan testId="collapse"
                button "Show" press=showSpan testId="show"
                button "Edit" press=editLead testId="edit"
                button "AppendHidden" press=appendHidden testId="append-hidden"
              text color="#000000" testId="paragraph"
                text lead
                text "\(secret)" color="#cc0000" visibility=spanVis
                text "\(tail)"
                if extraHidden
                  text " Appended hidden note " color="#0000cc" visibility="hidden"
        """
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 600, height: 400)).error)
        let p = session.presenter
        let hideButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "hide" })
        let collapseButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "collapse" })
        let showButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "show" })
        let editButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "edit" })
        let appendHiddenButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "append-hidden" })
        let node = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "paragraph" })
        let reader = try XCTUnwrap(session.text.readerParagraphs[node.id])

        func scanInk() throws -> (red: Bool, dark: Bool) {
            let rep = try XCTUnwrap(Capture.picture(of: p.viewport, scale: 1))
            let rect = node.convert(node.bounds, to: p.viewport).intersection(p.viewport.bounds)
            let minX = max(0, Int(rect.minX.rounded(.up)) + 4)
            let maxX = min(rep.pixelsWide - 1, Int(rect.maxX.rounded(.down)) - 4)
            let minY = max(0, Int(rect.minY.rounded(.up)) + 4)
            let maxY = min(rep.pixelsHigh - 1, Int(rect.maxY.rounded(.down)) - 4)
            var red = false, dark = false
            guard minX <= maxX, minY <= maxY else { return (false, false) }
            for y in stride(from: minY, through: maxY, by: 2) {
                for x in stride(from: minX, through: maxX, by: 2) {
                    guard let c = rep.sRGBColorAt(x: x, y: y) else { continue }
                    if c.redComponent > 0.55 && c.greenComponent < 0.35 && c.blueComponent < 0.35 { red = true }
                    if c.redComponent < 0.35 && c.greenComponent < 0.35 && c.blueComponent < 0.35 { dark = true }
                    if red && dark { return (true, true) }
                }
            }
            return (red, dark)
        }

        p.refreshVisibleText()
        waitFor("visible inline reader settles and paints pixels") {
            reader.settled != nil && reader.hasPixels
        }
        let settledHeight = try XCTUnwrap(reader.accepted?.metadata.height)
        XCTAssertNotNil(node.layer?.sublayers?.first { $0.contents is IOSurface })
        let initialInk = try scanInk()
        XCTAssertTrue(initialInk.red, "visible red inline span paints before hiding")
        XCTAssertTrue(initialInk.dark, "visible dark inline runs paint before hiding")

        // Hold the worker and hide only the inline span inside the still-visible paragraph.
        RegionTextExecutor.queue.isSuspended = true
        p.press(hideButton.id)
        XCTAssertFalse(node.cssVisibilityHidden, "the enclosing paragraph remains visibility: visible")
        XCTAssertNotNil(reader.accepted, "layout metrics stay preserved while replacement shapes")
        XCTAssertEqual(node.frame.height, settledHeight, accuracy: 1)
        XCTAssertFalse(reader.hasPixels, "hiding an inline span must retire displayed pixels immediately")
        XCTAssertNil(reader.raster)
        XCTAssertNil(node.layer?.sublayers?.first { $0.contents is IOSurface },
                     "hiding an inline span must detach the old ink sublayer immediately")
        XCTAssertFalse(reader.present(in: node))
        p.refreshVisibleText()
        node.displayIfNeeded()
        XCTAssertNil(node.layer?.sublayers?.first { $0.contents is IOSurface })
        XCTAssertFalse(try scanInk().red, "capture must not show the hidden span's glyphs while worker is held")

        // Release the worker: visible runs paint again, hidden span stays blank, height unchanged.
        RegionTextExecutor.queue.isSuspended = false
        waitFor("reader with hidden inline span settles") {
            reader.settled != nil && reader.hasPixels && node.layer?.sublayers?.first { $0.contents is IOSurface } != nil
        }
        XCTAssertEqual(node.frame.height, settledHeight, accuracy: 1)
        let settledHiddenInk = try scanInk()
        XCTAssertFalse(settledHiddenInk.red, "hidden inline span paints nothing after settling")
        XCTAssertTrue(settledHiddenInk.dark, "visible inline siblings still paint after settling")

        // Editing a visible sibling while the hidden span stays hidden keeps displayed pixels up.
        RegionTextExecutor.queue.isSuspended = true
        p.press(editButton.id)
        XCTAssertTrue(reader.hasPixels, "editing a visible run when no run is newly hidden keeps pixels until replacement publishes")
        XCTAssertNotNil(node.layer?.sublayers?.first { $0.contents is IOSurface })
        RegionTextExecutor.queue.isSuspended = false
        waitFor("sibling edit settles") {
            reader.settled != nil && reader.hasPixels
        }

        // Restore visibility on the inline span: red ink returns.
        p.press(showButton.id)
        p.refreshVisibleText()
        waitFor("restored inline span publishes") {
            reader.settled != nil && reader.hasPixels
        }
        XCTAssertTrue(try scanInk().red, "restored inline span paints red ink again")

        // Appending a newly created `visibility: hidden` span hides no previously
        // visible run, so displayed pixels must stay up while the replacement waits.
        RegionTextExecutor.queue.isSuspended = true
        p.press(appendHiddenButton.id)
        XCTAssertTrue(reader.hasPixels, "appending a brand-new hidden span must keep existing visible pixels up")
        XCTAssertNotNil(node.layer?.sublayers?.first { $0.contents is IOSurface })
        RegionTextExecutor.queue.isSuspended = false
        waitFor("reader with appended hidden span settles") {
            reader.settled != nil && reader.hasPixels
        }

        // `visibility: collapse` on an inline span retires pixels immediately too.
        RegionTextExecutor.queue.isSuspended = true
        p.press(collapseButton.id)
        XCTAssertFalse(reader.hasPixels)
        XCTAssertNil(node.layer?.sublayers?.first { $0.contents is IOSurface })
        XCTAssertEqual(node.frame.height, settledHeight, accuracy: 1)
        XCTAssertFalse(try scanInk().red)
    }

    /// Replacing a nested reader whose anchored offset no longer exists in the
    /// replacement text must discard the anchor rather than anchoring to the
    /// paragraph's bottom; surviving anchors whose desired scroll exceeds the
    /// scroller's constrained bounds must select the raster band and place the
    /// viewport at the same constrained scroll position so no strip is left uncovered.
    func testNestedReaderDiscardsMissingAnchorAndClampsSurvivingAnchorToViewport() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "reader-anchor-bounds")
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400),
                              styleMask: [], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = session.presenter.viewport
        defer {
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
            waitForMainQueue()
            window.close(); session.destroy()
        }
        let shortText = String(repeating: "0000 1111 2222 3333 ", count: 3500) // 70,000 chars
        let longText = shortText + String(repeating: "4444 5555 6666 7777 ", count: 3500) // 140,000 chars
        XCTAssertGreaterThan(shortText.utf8.count, 65536)
        XCTAssertGreaterThan(longText.utf8.count, 131072)
        let source = """
        component App
          state mode = 0
          action toShortSameFont
            mode = 1
          action toShortBigFont
            mode = 2
          action toLong
            mode = 0
          view
            column width="100%"
              row height=40
                button "Short" press=toShortSameFont testId="short"
                button "ShortBig" press=toShortBigFont testId="short-big"
                button "Long" press=toLong testId="long"
              box width=560 height=700 overflow-y="scroll" testId="inner"
                text (mode == 0 ? "\(longText)" : "\(shortText)") font-family="monospace" font-size=(mode == 2 ? 18 : 13) testId="paragraph"
              box height=1200 width="100%"
        """
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 600, height: 400)).error)
        let p = session.presenter
        let shortButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "short" })
        let shortBigButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "short-big" })
        let longButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "long" })
        let innerBox = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "inner" })
        let innerScroll = try XCTUnwrap(innerBox.scroll)
        let innerDoc = try XCTUnwrap(innerScroll.documentView)
        let outerScroll = p.viewport
        let node = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "paragraph" })
        let reader = try XCTUnwrap(session.text.readerParagraphs[node.id])

        func scrollOuter(_ y: CGFloat, refresh: Bool = true) {
            outerScroll.contentView.scroll(to: CGPoint(x: 0, y: y))
            outerScroll.reflectScrolledClipView(outerScroll.contentView)
            if refresh { p.refreshVisibleText() }
        }
        func scrollInner(_ y: CGFloat, refresh: Bool = true) {
            innerScroll.contentView.scroll(to: CGPoint(x: 0, y: y))
            innerScroll.reflectScrolledClipView(innerScroll.contentView)
            if refresh { p.refreshVisibleText() }
        }
        func assertRasterCoversVisibleViewport(_ message: String) throws {
            let published = try XCTUnwrap(reader.raster?.request, message)
            let meta = try XCTUnwrap(reader.accepted?.metadata, message)
            let port = p.textScrollportRect(node)
            XCTAssertFalse(port.isEmpty, message)
            let visibleTop = max(0, port.minY - node.contentBox().minY)
            let visibleBottom = min(meta.height, visibleTop + port.height)
            XCTAssertLessThanOrEqual(published.scroll.y, visibleTop,
                                     "\(message): raster top \(published.scroll.y) must cover visibleTop \(visibleTop)")
            XCTAssertGreaterThanOrEqual(published.scroll.y + published.size.height, visibleBottom,
                                        "\(message): raster bottom \(published.scroll.y + published.size.height) must cover visibleBottom \(visibleBottom)")
        }

        // Clip the inner scroller's top 200 pt with the outer scroller (40 pt header + 200 pt).
        scrollOuter(240, refresh: false)
        scrollInner(500)
        waitFor("long nested reader settles") {
            reader.settled != nil && reader.hasPixels
        }
        let longMeta = try XCTUnwrap(reader.accepted?.metadata)
        let longSHA = longMeta.sourceSHA256

        // 1. Scroll to a line whose source offset lies beyond `shortText.utf16.count`, yet
        //    below `shortText`'s height at font-size 18: replacing with `shortText` at font-size 18
        //    must discard the missing anchor (staying near the current scroll) instead of jumping
        //    to the paragraph's bottom and publishing pixels past the clamped viewport.
        let pastShortLine = try XCTUnwrap(longMeta.lines.firstIndex { $0.range.location > shortText.utf16.count + 2000 })
        let pastShortTop = pastShortLine == 0 ? 0 : longMeta.lineBottoms[pastShortLine - 1]
        let pastShortScrollY = max(0, pastShortTop - 200)
        scrollInner(pastShortScrollY)
        waitFor("long nested reader settles past shortText offset") {
            reader.settled != nil && reader.hasPixels
        }
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        let scrollBeforeMissingAnchor = innerScroll.contentView.bounds.minY

        p.press(shortBigButton.id)
        p.refreshVisibleText()
        waitFor("replacement with missing anchor publishes") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 != longSHA
        }
        let shortBigMeta = try XCTUnwrap(reader.accepted?.metadata)
        let maxShortBigScroll = max(0, shortBigMeta.height - innerScroll.contentView.bounds.height)
        XCTAssertLessThan(scrollBeforeMissingAnchor, maxShortBigScroll - 500,
                          "test precondition: current scroll must lie well before shortBig's bottom")
        XCTAssertEqual(innerScroll.contentView.bounds.minY, scrollBeforeMissingAnchor, accuracy: 2,
                       "missing anchor offset must be discarded rather than scrolling to the paragraph's end")
        try assertRasterCoversVisibleViewport("missing anchor inside replacement height")

        // 2. Also check when the scroll position itself lies beyond the shortened replacement's
        //    height: AppKit clamps scroll to the end, and the published raster must cover that
        //    clamped visible band on first publication.
        p.press(longButton.id)
        p.refreshVisibleText()
        waitFor("long reader restored") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 == longSHA
        }
        let deepScrollY = max(0, longMeta.height - 2000)
        scrollInner(deepScrollY)
        waitFor("long reader settles near bottom") {
            reader.settled != nil && reader.hasPixels
        }
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()

        p.press(shortButton.id)
        p.refreshVisibleText()
        waitFor("shortened replacement publishes when scrolled past its end") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 != longSHA
        }
        try assertRasterCoversVisibleViewport("missing anchor past replacement height")

        // 3. Surviving anchor whose target scroll exceeds the replacement's constrained bottom:
        //    anchor at a source offset near the end of `shortText` (still present in `shortText`),
        //    then switch to `shortBig` (larger font pushes that line near the bottom so the
        //    unclamped scroll target exceeds `maxScrollY`). Both band selection and publication
        //    must use the same constrained scroll position so the viewport is fully covered.
        p.press(longButton.id)
        p.refreshVisibleText()
        waitFor("long reader restored for clamped surviving anchor") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 == longSHA
        }
        let nearEndOffset = shortText.utf16.count - 300
        let survivingLine = try XCTUnwrap(longMeta.lines.firstIndex { NSMaxRange($0.range) > nearEndOffset })
        let survivingTop = survivingLine == 0 ? 0 : longMeta.lineBottoms[survivingLine - 1]
        scrollInner(max(0, survivingTop - 200))
        waitFor("long reader settles on surviving offset near shortText end") {
            reader.settled != nil && reader.hasPixels
        }
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()

        p.press(shortBigButton.id)
        p.refreshVisibleText()
        waitFor("clamped surviving anchor publishes") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 != longSHA
        }
        let clampedExpectedScroll = max(0, innerDoc.frame.height - innerScroll.contentView.bounds.height)
        XCTAssertEqual(innerScroll.contentView.bounds.minY, clampedExpectedScroll, accuracy: 1,
                       "surviving anchor near the bottom must clamp to the scroller's constrained maximum")
        XCTAssertEqual(RegionTextExecutor.queue.operationCount, 0,
                       "first published raster must already cover the clamped viewport without a second pass")
        try assertRasterCoversVisibleViewport("bottom-clamped surviving anchor")

        // 4. Surviving anchor whose target scroll falls below 0 (top-clamped when shrinking
        //    from font-size 18 to 13 near the top while outer clips 200 pt): inner clamps to 0,
        //    visible top becomes 200, and the first published raster covers [200, 600].
        scrollInner(100)
        waitFor("shortBig settles near top") {
            reader.settled != nil && reader.hasPixels
        }
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        let shortBigID = try XCTUnwrap(reader.accepted?.id)
        p.press(shortButton.id)
        p.refreshVisibleText()
        waitFor("top-clamped surviving anchor publishes") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.id != shortBigID
        }
        XCTAssertEqual(innerScroll.contentView.bounds.minY, 0, accuracy: 1,
                       "surviving anchor shifting above 0 must clamp inner scroll to 0")
        XCTAssertEqual(innerDoc.visibleRect.minY, 200, accuracy: 1)
        XCTAssertEqual(RegionTextExecutor.queue.operationCount, 0,
                       "first published raster must already cover the top-clamped viewport")
        try assertRasterCoversVisibleViewport("top-clamped surviving anchor")
    }

    /// `NSClipView.contentInsets` is already stored in magnified document
    /// coordinates. Under `magnification = 2.0`, a same-width edit while
    /// scrolled into the bottom inset must keep its scroll origin; under
    /// `magnification = 0.5`, bottom-clamped surviving anchors and shrinking
    /// unanchored edits must select a band covering AppKit's clamped viewport
    /// on first publication.
    func testZoomedReaderWithContentInsetsConstrainsScrollAndRasterBand() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "reader-zoomed-insets")
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 460),
                              styleMask: [], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = session.presenter.viewport
        defer {
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
            waitForMainQueue()
            window.close(); session.destroy()
        }
        let shortText = String(repeating: "0000 1111 2222 3333 ", count: 3500) // 70,000 chars
        let longTextA = shortText + String(repeating: "4444 5555 6666 7777 ", count: 3500) // 140,000 chars
        let longTextB = shortText + String(repeating: "5555 6666 7777 8888 ", count: 3500) // 140,000 chars
        XCTAssertGreaterThan(shortText.utf8.count, 65536)
        XCTAssertGreaterThan(longTextA.utf8.count, 131072)
        let source = """
        component App
          state mode = 0
          action toLongA
            mode = 0
          action toLongB
            mode = 1
          action toLongBig
            mode = 2
          action toLongSmall
            mode = 3
          action toShortSmall
            mode = 4
          view
            column width="100%"
              row height=40
                button "LongA" press=toLongA testId="long-a"
                button "LongB" press=toLongB testId="long-b"
                button "LongBig" press=toLongBig testId="long-big"
                button "LongSmall" press=toLongSmall testId="long-small"
                button "ShortSmall" press=toShortSmall testId="short-small"
              box width=560 height=400 overflow-y="scroll" testId="inner"
                text (mode == 4 ? "\(shortText)" : (mode == 1 ? "\(longTextB)" : "\(longTextA)")) font-family="monospace" font-size=(mode == 2 ? 24 : (mode == 3 ? 10 : 13)) testId="paragraph"
        """
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 600, height: 460)).error)
        let p = session.presenter
        let longAButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "long-a" })
        let longBButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "long-b" })
        let longBigButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "long-big" })
        let longSmallButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "long-small" })
        let shortSmallButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "short-small" })
        let innerBox = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "inner" })
        let innerScroll = try XCTUnwrap(innerBox.scroll)
        let innerClip = innerScroll.contentView
        let innerDoc = try XCTUnwrap(innerScroll.documentView)
        let outerScroll = p.viewport
        let node = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "paragraph" })
        let reader = try XCTUnwrap(session.text.readerParagraphs[node.id])

        innerScroll.allowsMagnification = true
        innerScroll.minMagnification = 0.25
        innerScroll.maxMagnification = 4.0
        innerScroll.contentInsets = NSEdgeInsets(top: 60, left: 0, bottom: 260, right: 0)

        func scrollInner(_ y: CGFloat, refresh: Bool = true) {
            innerClip.scroll(to: CGPoint(x: 0, y: y))
            innerScroll.reflectScrolledClipView(innerClip)
            if refresh { p.refreshVisibleText() }
        }
        func stepWorkerPhase() {
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
            RegionTextExecutor.queue.isSuspended = true
            waitForMainQueue()
        }
        func assertRasterCoversVisibleViewport(_ message: String) throws {
            let published = try XCTUnwrap(reader.raster?.request, message)
            let meta = try XCTUnwrap(reader.accepted?.metadata, message)
            let port = p.textScrollportRect(node)
            XCTAssertFalse(port.isEmpty, message)
            let visibleTop = max(0, port.minY - node.contentBox().minY)
            let visibleBottom = min(meta.height, visibleTop + port.height)
            XCTAssertLessThanOrEqual(published.scroll.y, visibleTop,
                                     "\(message): raster top \(published.scroll.y) must cover visibleTop \(visibleTop)")
            XCTAssertGreaterThanOrEqual(published.scroll.y + published.size.height, visibleBottom,
                                        "\(message): raster bottom \(published.scroll.y + published.size.height) must cover visibleBottom \(visibleBottom)")
        }

        // 1. Magnification 2.0: keep `node.pixelScale <= 2` on Retina displays by
        //    counter-scaling the outer scroll view while `innerScroll.magnification == 2.0`.
        let backing = window.backingScaleFactor
        if backing > 1 {
            outerScroll.minMagnification = min(outerScroll.minMagnification, 1 / backing)
            outerScroll.magnification = 1 / backing
            outerScroll.contentView.scroll(to: .zero)
            outerScroll.reflectScrolledClipView(outerScroll.contentView)
            outerScroll.tile()
        }
        innerScroll.magnification = 2.0
        innerScroll.tile()
        window.layoutIfNeeded()
        XCTAssertEqual(innerClip.contentInsets.top, 30, accuracy: 0.5)
        XCTAssertEqual(innerClip.contentInsets.bottom, 130, accuracy: 0.5)
        p.refreshVisibleText()
        waitFor("reader settles at magnification 2.0") {
            reader.settled != nil && reader.hasPixels
        }
        let maxBottom2x = innerDoc.frame.maxY + innerClip.contentInsets.bottom - innerClip.bounds.height
        XCTAssertEqual(
            innerClip.constrainBoundsRect(NSRect(origin: CGPoint(x: 0, y: maxBottom2x), size: innerClip.bounds.size)).origin.y,
            maxBottom2x, accuracy: 0.5
        )
        scrollInner(maxBottom2x)
        waitFor("reader settles at bottom inset under magnification 2.0") {
            reader.settled != nil && reader.hasPixels
        }
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        let shaAt2x = try XCTUnwrap(reader.accepted?.metadata.sourceSHA256)
        XCTAssertEqual(innerClip.bounds.minY, maxBottom2x, accuracy: 0.5)

        p.press(longBButton.id)
        p.refreshVisibleText()
        waitFor("same-width identical-break edit publishes at magnification 2.0") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 != shaAt2x
        }
        XCTAssertEqual(innerClip.bounds.minY, maxBottom2x, accuracy: 1,
                       "same-width edit at bottom contentInset under magnification 2.0 must not jump scroll upward")
        try assertRasterCoversVisibleViewport("magnification 2.0 bottom inset")

        // 2. Magnification 0.5: AppKit stores `clip.contentInsets` as (120, 520).
        //    Drop `innerScroll.magnification` before restoring `outerScroll.magnification`
        //    so a 2x Retina display never transiently reaches `pixelScale == 4.0`.
        innerScroll.magnification = 0.5
        innerScroll.tile()
        if backing > 1 {
            outerScroll.magnification = 1.0
            outerScroll.contentView.scroll(to: .zero)
            outerScroll.reflectScrolledClipView(outerScroll.contentView)
            outerScroll.tile()
        }
        window.layoutIfNeeded()
        XCTAssertEqual(innerClip.contentInsets.top, 120, accuracy: 0.5)
        XCTAssertEqual(innerClip.contentInsets.bottom, 520, accuracy: 0.5)
        scrollInner(500)
        waitFor("reader settles at magnification 0.5") {
            reader.settled != nil && reader.hasPixels
        }
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        let longMeta = try XCTUnwrap(reader.accepted?.metadata)
        let longBSHA = longMeta.sourceSHA256

        // 2a. Bottom-clamped surviving anchor under magnification 0.5:
        //     settle at the bottom of 24 pt text (`port.height == 280`), then shrink
        //     to 10 pt so the anchored line moves close to the bottom and gets clamped.
        p.press(longBigButton.id)
        p.refreshVisibleText()
        waitFor("24 pt reader settles at magnification 0.5") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 != longBSHA
        }
        let bottom24 = innerDoc.frame.maxY + innerClip.contentInsets.bottom - innerClip.bounds.height
        scrollInner(bottom24)
        waitFor("24 pt reader settles at bottom inset under magnification 0.5") {
            reader.settled != nil && reader.hasPixels
        }
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        let big24ID = try XCTUnwrap(reader.accepted?.id)

        RegionTextExecutor.queue.isSuspended = true
        p.press(longSmallButton.id)
        p.refreshVisibleText()
        stepWorkerPhase() // shape completes; 1st raster queued
        stepWorkerPhase() // 1st raster publishes; any refill stays queued while suspended
        XCTAssertNotNil(reader.settled)
        XCTAssertTrue(reader.hasPixels)
        XCTAssertNotEqual(reader.accepted?.id, big24ID)
        let clampedBottomHalf = innerDoc.frame.maxY + innerClip.contentInsets.bottom - innerClip.bounds.height
        XCTAssertEqual(innerClip.bounds.minY, clampedBottomHalf, accuracy: 1,
                       "bottom-clamped surviving anchor under magnification 0.5 must land on AppKit's bottom clamp")
        try assertRasterCoversVisibleViewport("magnification 0.5 bottom-clamped surviving anchor")
        let firstSerial2a = try XCTUnwrap(reader.raster?.request.serial)
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        XCTAssertEqual(reader.raster?.request.serial, firstSerial2a,
                       "first published raster under magnification 0.5 must cover the clamped viewport without a second pass")

        // 2b. Shrinking unanchored candidate under magnification 0.5.
        p.press(longAButton.id)
        p.refreshVisibleText()
        waitFor("long reader restored at magnification 0.5") {
            reader.settled != nil && reader.hasPixels && reader.accepted?.metadata.sourceSHA256 == shaAt2x
        }
        let deepY = max(0, innerDoc.frame.maxY + innerClip.contentInsets.bottom - innerClip.bounds.height - 100)
        scrollInner(deepY)
        waitFor("long reader settles near bottom at magnification 0.5") {
            reader.settled != nil && reader.hasPixels
        }
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()

        RegionTextExecutor.queue.isSuspended = true
        p.press(shortSmallButton.id)
        p.refreshVisibleText()
        stepWorkerPhase() // shape completes; 1st raster queued
        stepWorkerPhase() // 1st raster publishes
        XCTAssertNotNil(reader.settled)
        XCTAssertTrue(reader.hasPixels)
        XCTAssertNotEqual(reader.accepted?.metadata.sourceSHA256, shaAt2x)
        try assertRasterCoversVisibleViewport("magnification 0.5 shrinking unanchored candidate")
        let firstSerial2b = try XCTUnwrap(reader.raster?.request.serial)
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        XCTAssertEqual(reader.raster?.request.serial, firstSerial2b,
                       "shrinking unanchored candidate under magnification 0.5 must cover clamped viewport on first publish")
    }

    /// When a reader paragraph starts at the document's top and an unanchored
    /// candidate finishes during elastic top overscroll (`scrollY < 0`, where
    /// `document.visibleRect.minY == 0`), `requestViewport()` must not shift the
    /// band origin downward into the document.
    func testElasticTopOverscrollDoesNotShiftUnanchoredReaderBandDownward() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "reader-top-overscroll")
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1600, height: 900),
                              styleMask: [], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = session.presenter.viewport
        defer {
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
            waitForMainQueue()
            window.close(); session.destroy()
        }
        let textA = String(repeating: "Elastic top overscroll alpha words ", count: 2400)
        let textB = String(repeating: "Elastic top overscroll beta words ", count: 2400)
        XCTAssertGreaterThan(textA.utf8.count, 65536)
        XCTAssertGreaterThan(textB.utf8.count, 65536)
        let source = """
        component App
          state version = 0
          action next
            version = version + 1
          view
            column width="100%"
              text (version == 0 ? "\(textA)" : "\(textB)") testId="paragraph"
              button "Next" press=next testId="next"
        """
        RegionTextExecutor.queue.isSuspended = true
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 1600, height: 900)).error)
        let p = session.presenter
        let nextButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "next" })
        let node = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "paragraph" })
        let reader = try XCTUnwrap(session.text.readerParagraphs[node.id])
        let scroll = try XCTUnwrap(node.enclosingScrollView)
        let clip = scroll.contentView

        func stepWorkerPhase() {
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
            RegionTextExecutor.queue.isSuspended = true
            waitForMainQueue()
        }
        func assertCoversTopDuringOverscroll(_ message: String) throws {
            let published = try XCTUnwrap(reader.raster?.request, message)
            let port = p.textScrollportRect(node)
            XCTAssertFalse(port.isEmpty, message)
            let visibleTop = max(0, port.minY - node.contentBox().minY)
            XCTAssertEqual(visibleTop, 0, accuracy: 0.5, message)
            XCTAssertLessThanOrEqual(published.scroll.y, visibleTop,
                                     "\(message): raster top \(published.scroll.y) must cover top of document 0")
            XCTAssertGreaterThanOrEqual(published.scroll.y + published.size.height, visibleTop + port.height,
                                        "\(message): raster bottom must cover visible viewport")
        }

        // 1. Initial shape finishes during elastic top overscroll (`scrollY == -400`).
        scroll.verticalScrollElasticity = .allowed
        clip.scroll(to: CGPoint(x: 0, y: -400))
        XCTAssertEqual(clip.bounds.minY, -400, accuracy: 1, "test precondition: elastic top overscroll active")
        XCTAssertEqual(p.textScrollportRect(node).minY, 0, accuracy: 0.5)
        XCTAssertEqual(node.contentBox().minY, 0, accuracy: 0.5)
        p.refreshVisibleText()
        stepWorkerPhase() // initial shape completes; 1st raster queued
        stepWorkerPhase() // 1st raster publishes
        XCTAssertNotNil(reader.settled)
        XCTAssertTrue(reader.hasPixels)
        try assertCoversTopDuringOverscroll("initial shape during elastic top overscroll")
        let initialSerial = try XCTUnwrap(reader.raster?.request.serial)
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        XCTAssertEqual(reader.raster?.request.serial, initialSerial,
                       "initial raster during elastic top overscroll must cover y=0 without a second pass")
        let sha0 = try XCTUnwrap(reader.accepted?.metadata.sourceSHA256)

        // 2. Replacement text edit finishes during elastic top overscroll (`scrollY == -400`).
        RegionTextExecutor.queue.isSuspended = true
        clip.scroll(to: CGPoint(x: 0, y: -400))
        XCTAssertEqual(clip.bounds.minY, -400, accuracy: 1)
        XCTAssertEqual(p.textScrollportRect(node).minY, 0, accuracy: 0.5)
        p.press(nextButton.id)
        p.refreshVisibleText()
        stepWorkerPhase() // replacement shape completes; 1st raster queued
        stepWorkerPhase() // 1st raster publishes
        XCTAssertNotNil(reader.settled)
        XCTAssertTrue(reader.hasPixels)
        XCTAssertNotEqual(reader.accepted?.metadata.sourceSHA256, sha0)
        try assertCoversTopDuringOverscroll("replacement edit during elastic top overscroll")
        let replacementSerial = try XCTUnwrap(reader.raster?.request.serial)
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitForMainQueue()
        XCTAssertEqual(reader.raster?.request.serial, replacementSerial,
                       "replacement raster during elastic top overscroll must cover y=0 without a second pass")
    }

    func testRefusedInPlaceBootRestoresReaderParagraphs() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "region-reader-checkpoint")
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1200, height: 700),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = session.presenter.viewport
        defer { window.close(); session.destroy() }

        let largeText = String(repeating: "Region reader checkpoint paragraph text for refused boot recovery. ", count: 1400)
        let source = """
        component App
          view
            column width="100%"
              text "\(largeText)" testId="paragraph"
        """
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 1200, height: 700)).error)
        let node = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "paragraph" })
        let reader = try XCTUnwrap(session.text.readerParagraphs[node.id])
        let heldBefore = PresentedText.readersHeld
        XCTAssertTrue(session.text.readerHolds(node.id))

        // Installing a candidate's font catalog calls `PresentedText.reset()`, emptying `readerParagraphs`.
        // Restoring the checkpoint after a refused in-place boot must put the surviving views' readers back.
        let cp = session.text.checkpoint()
        session.text.install(nil)
        XCTAssertTrue(session.text.readerParagraphs.isEmpty)
        XCTAssertFalse(session.text.readerHolds(node.id))
        session.text.restore(cp)
        XCTAssertTrue(session.text.readerParagraphs[node.id] === reader)
        XCTAssertTrue(session.text.readerHolds(node.id))
        XCTAssertEqual(PresentedText.readersHeld, heldBefore)

        // End-to-end refused in-place `boot(plan:)` leaves the surviving view's reader intact.
        let refused = session.boot(plan: Data("not-a-plan".utf8), size: CGSize(width: 1200, height: 700))
        XCTAssertNotNil(refused.error)
        XCTAssertTrue(session.text.readerParagraphs[node.id] === reader)
        XCTAssertTrue(session.text.readerHolds(node.id))
    }
}
#endif
