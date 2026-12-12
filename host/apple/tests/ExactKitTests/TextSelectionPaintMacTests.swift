#if os(macOS)
import AppKit
import IOSurface
import XCTest
@testable import ExactKit

extension TextSelectionMacTests {
    /// LLP 1115.000 D7.9: which selected glyphs take AppKit's colour for text
    /// on the selection's fill is as an `NSTextView` has it (measured on
    /// macOS 27.0, a key window and one that is not alike). Dark: every one,
    /// whatever its ink. Light: text nobody coloured and text in a role turn
    /// black, an inline link too; a colour its author fixed keeps its ink at
    /// its own alpha, with its underline: a literal (red stays red), a
    /// `light-dark()` pair and a colour from the app's asset catalogue. What
    /// is not selected keeps its ink always.
    func testSelectedGlyphsKeepTheInkAppKitKeeps() throws {
        XCTAssertEqual(TextSelection.ink(focused: true), .selectedTextColor)
        XCTAssertEqual(TextSelection.ink(focused: false), .unemphasizedSelectedTextColor)
        XCTAssertTrue(TextSelection.keepsFixedInk(dark: false))
        XCTAssertFalse(TextSelection.keepsFixedInk(dark: true))
        let (session, _) = laidOut("")
        defer { session.destroy() }
        let p = session.presenter
        // The page is 300 points tall. A view outside the window is never
        // displayed, and the swatch below is a plain view with no drawing
        // of Exact's for a capture to make again. The rows are 860 points
        // wide, in a page of 900: enough pixels for a surface at 1× too
        // (`TextRasterizer.minPixels`), so a display of any scale tests the
        // rasterized paragraph a Retina one shows.
        window.setContentSize(NSSize(width: 900, height: 300))
        // A full block's middle is ink and nothing else; the space between
        // the words is the fill, and the underline where it crosses it.
        let role: [String: Any] = ["sys": "secondaryLabelColor", "c": [[60, 60, 67, 153], [235, 235, 245, 153]]]
        let link: [String: Any] = ["sys": "linkColor", "c": [[0, 104, 218, 255], [65, 156, 255, 255]]]
        let rows: [(name: String, color: Any?, underlined: Bool, keeps: Bool)] = [
            ("a literal", [255, 0, 0, 255], true, true),
            ("a literal at half strength", [255, 0, 0, 128], false, true),
            ("a light-dark() pair", [[153, 0, 0, 255], [255, 153, 153, 255]], false, true),
            // No catalogue here: its fallback pair is what draws, and the kind is still the name's.
            ("a colour from the asset catalogue", ["sys": "named:Brand", "c": [[0, 0, 153, 255], [153, 153, 255, 255]]] as [String: Any], false, true),
            ("a role", role, true, false),
            ("nothing written", nil, false, false),
            ("an ancestor's underline", role, true, false),
            ("an ancestor's strike", role, false, false),
        ]
        var ops: [[String: Any]] = []
        for (i, row) in rows.enumerated() {
            var style: [String: Any] = ["font_size": 16.0, "line_height": "20px"]
            if let color = row.color { style["text_color"] = color }
            if row.underlined && i < 6 { style["text_decoration_line"] = "underline" }
            ops.append(["op": "create", "id": 10 + i, "kind": "text", "props": ["text": "████ ████"], "style": style])
            if i >= 6 {
                ops.append(["op": "create", "id": 100 + i, "kind": "view",
                            "style": ["text_color": role, "text_decoration_line": i == 6 ? "underline" : "line-through"]])
                ops.append(["op": "children", "id": 100 + i, "ids": [10 + i]])
                ops.append(["op": "frame", "id": 100 + i, "x": 0, "y": i * 30, "w": 860, "h": 20])
            }
        }
        // One paragraph of three runs: a literal, a link in the link role, a pair.
        func run(_ id: Int, _ text: String, _ color: Any, href: String? = nil) -> [String: Any] {
            ["id": id, "parent": 20, "paint": true, "style": ["font_size": 16.0, "text_color": color],
             "props": href.map { ["text": text, "href": $0] } ?? ["text": text]]
        }
        ops.append(["op": "create", "id": 20, "kind": "text", "style": ["font_size": 16.0, "line_height": "20px"]])
        ops.append(["op": "paragraph", "id": 20, "runs": [
            run(21, "██ ", [0, 128, 0, 255]), run(22, "██ ", link, href: "https://example.com/"), run(23, "██", [[153, 0, 0, 255], [255, 153, 153, 255]]),
        ]])
        let ids = rows.indices.map { $0 >= 6 ? 100 + $0 : 10 + $0 } + [20]
        ops.append(["op": "create", "id": 2, "kind": "view"])
        ops.append(["op": "children", "id": 2, "ids": ids])
        ops.append(["op": "roots", "ids": [2]])
        ops.append(["op": "frame", "id": 2, "x": 0, "y": 0, "w": 900, "h": 300])
        for (i, id) in ids.enumerated() {
            ops.append(["op": "frame", "id": id, "x": 0, "y": Double(i * 30), "w": 860, "h": 20])
            if i >= 6 && i < rows.count { ops.append(["op": "frame", "id": 10 + i, "x": 0, "y": 0, "w": 860, "h": 20]) }
        }
        p.apply(wireBatch(ops))
        let texts = try (rows.indices.map { 10 + $0 } + [20]).map { try XCTUnwrap(p.views[UInt32($0)]) }
        XCTAssertTrue(texts.allSatisfy(\.rastersText), "each paragraph is large enough for a surface")
        // A system colour as this kind of picture shows it, in the window's appearance.
        let swatch = Swatch(frame: NSRect(x: 0, y: 290, width: 10, height: 10))
        p.root.addSubview(swatch)
        func painted(_ color: NSColor) throws -> NSColor {
            swatch.color = color
            return try XCTUnwrap(Capture.picture(of: swatch)?.paintedColorAt(x: 2, y: 2))
        }
        func near(_ got: NSColor, _ want: NSColor, _ by: CGFloat = 0.03) -> Bool {
            abs(got.redComponent - want.redComponent) < by && abs(got.greenComponent - want.greenComponent) < by
                && abs(got.blueComponent - want.blueComponent) < by && abs(got.alphaComponent - want.alphaComponent) < by
        }
        /// An ink as a picture of its own paragraph shows it (part
        /// transparent, on nothing), painted on the fill instead.
        func on(_ fill: NSColor, _ ink: NSColor) -> NSColor {
            let a = ink.alphaComponent
            return NSColor(srgbRed: ink.redComponent * a + fill.redComponent * (1 - a), green: ink.greenComponent * a + fill.greenComponent * (1 - a),
                           blue: ink.blueComponent * a + fill.blueComponent * (1 - a), alpha: 1)
        }
        typealias Glyph = (x: CGFloat, width: CGFloat)
        func picture(_ node: NodeView) throws -> (Glyph, CGFloat) -> NSColor {
            let rep = try XCTUnwrap(Capture.picture(of: node))
            let scale = CGFloat(rep.pixelsWide) / rep.size.width
            return { glyph, y in rep.sRGBColorAt(x: Int((glyph.x + glyph.width / 2) * scale), y: Int(y * scale)) ?? .clear }
        }
        // Whether a paragraph's layer shows the surface it is owed.
        func shows(_ node: NodeView) -> Bool {
            guard let surface = node.textRaster, !node.textRasterUsesStrips, !node.needsTextRaster else { return false }
            return (node.textRasterOverflowLayer ?? node.layer)?.contents as? IOSurface === surface
        }
        // A frame, as AppKit and the display link run one; whether every paragraph then shows its surface.
        func surfaced() -> Bool {
            window.displayIfNeeded(); p.pump()
            return texts.allSatisfy(shows)
        }
        let owed = { "without a surface: \(texts.filter { !shows($0) }.map(\.id))" }
        var lightInks: [NSColor] = [], lightRuns: [NSColor] = []
        for dark in [false, true] {
            // A selection took a paragraph's surface down. Each is up again
            // before the appearance changes, so the change alone repaints it.
            waitFor("each paragraph's surface before the \(dark ? "dark" : "light") appearance", facts: owed, surfaced)
            window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
            // A surface keeps the old appearance's ink until its replacement
            // is installed: the display pass after the change asks workers
            // for it and the pump publishes it, a frame or more later
            // (TextRasterMac.swift).
            waitFor("each paragraph's surface in the \(dark ? "dark" : "light") appearance", facts: owed, surfaced)
            // A test process's window has the focus only if a person gave it.
            let focused = PageFacts.hasFocus(window)
            let ink = try painted(TextSelection.ink(focused: focused)), fill = try painted(TextSelection.fill(focused: focused))
            XCTAssertEqual(ink.redComponent, dark ? 1 : 0, accuracy: 0.01, "AppKit's selected text is \(dark ? "white" : "black") in the \(dark ? "dark" : "light") appearance")
            for (i, row) in rows.enumerated() {
                let node = try XCTUnwrap(p.views[UInt32(10 + i)]), name = "\(dark ? "dark" : "light"), \(row.name)"
                if i >= 6 {
                    let run = try XCTUnwrap(node.paragraphSpec().runs.first)
                    XCTAssertFalse(run.underlined)
                    XCTAssertTrue(run.decoration.isEmpty)
                    XCTAssertNotNil(i == 6 ? run.underlineColor : run.strikeColor)
                }
                let first = try glyph(node, 1), space = try glyph(node, 4), last = try glyph(node, 6)
                let baseline = node.paragraphBox().minY + (try XCTUnwrap(node.paragraphLayout())).baselines[0].rounded()
                let own = try picture(node)(first, 10)
                XCTAssertGreaterThan(own.alphaComponent, 0, "the unselected glyph draws")
                // A row not in a literal is in a pair or a role; the one with nothing written is in AppKit's text colour.
                if !dark { lightInks.append(own) } else if !(row.color is [Int]) {
                    XCTAssertFalse(near(own, lightInks[i]), "\(name): the change of appearance alone repaints it: \(own)")
                }
                if row.color == nil {
                    let text = try painted(.textColor)
                    XCTAssertTrue(near(own, text), "\(name): it is \(own), not AppKit's text colour, \(text)")
                }
                // A drag from the paragraph's start to the second word: the first word and its space.
                p.selection.begin(node, event: mouse(.leftMouseDown, node.convert(NSPoint(x: node.paragraphBox().minX, y: 10), to: nil)))
                p.selection.drag(mouse(.leftMouseDragged, node.convert(NSPoint(x: last.x - last.width, y: 10), to: nil)))
                XCTAssertEqual(p.selection.range(node), NSRange(location: 0, length: 5))
                let shown = try picture(node)
                // Down the space's column, from the baseline: the underline is in these rows.
                let underline = stride(from: baseline, to: baseline + 4, by: 0.5).map { shown(space, $0) }
                // Kept, a part-transparent ink is still part transparent: the
                // fill shows through it, blended as the context blends them.
                let wanted = row.keeps && !dark ? on(fill, own) : ink, by: CGFloat = own.alphaComponent < 0.99 && row.keeps && !dark ? 0.12 : 0.03
                XCTAssertTrue(near(shown(first, 10), wanted, by), "\(name): a selected glyph is \(shown(first, 10)), not \(wanted); its own ink is \(own)")
                XCTAssertTrue(near(shown(space, 10), fill), "\(name): the fill between the words is \(shown(space, 10)), not \(fill)")
                XCTAssertEqual(underline.contains { near($0, wanted, by) }, row.underlined, "\(name): the selected underline is the glyphs' colour: \(underline)")
                if i == 7 {
                    let strike = stride(from: baseline - 9, to: baseline - 3, by: 0.5).map { shown(space, $0) }
                    XCTAssertTrue(strike.contains { near($0, wanted, by) }, "\(name): the selected strike is solid: \(strike)")
                }
                XCTAssertTrue(near(shown(last, 10), own), "\(name): a glyph outside the selection keeps its ink: \(shown(last, 10))")
                p.selection.clear()
            }
            // The runs of one paragraph, all selected: each by its own colour's kind.
            let node = try XCTUnwrap(p.views[20]), name = dark ? "dark" : "light"
            let glyphs = try [0, 3, 6].map { try glyph(node, $0) }
            let own = try glyphs.map { try picture(node)($0, 10) }
            XCTAssertTrue(own.allSatisfy { $0.alphaComponent > 0 }, "each unselected run draws")
            if !dark { lightRuns = own } else {
                XCTAssertFalse(near(own[1], lightRuns[1]) || near(own[2], lightRuns[2]), "dark: the change of appearance alone repaints the link and the pair: \(own)")
            }
            p.selection.begin(node, event: mouse(.leftMouseDown, node.convert(NSPoint(x: 5, y: 10), to: nil), clicks: 3))
            XCTAssertEqual(p.selection.range(node), NSRange(location: 0, length: 8))
            let shown = try picture(node)
            XCTAssertFalse(near(own[1], ink) || near(own[0], ink) || near(own[2], ink), "\(name): no run begins in the selection's ink: \(own)")
            XCTAssertTrue(near(shown(glyphs[0], 10), dark ? ink : own[0]), "\(name): a run in a literal is \(shown(glyphs[0], 10)); its own ink is \(own[0])")
            XCTAssertTrue(near(shown(glyphs[1], 10), ink), "\(name): an inline link, in the link role, is \(shown(glyphs[1], 10)), not \(ink)")
            XCTAssertTrue(near(shown(glyphs[2], 10), dark ? ink : own[2]), "\(name): a run in a pair is \(shown(glyphs[2], 10)); its own ink is \(own[2])")
            p.selection.clear()
        }
    }

    /// LLP 1115.000 D7.9: the selection is filled as an `NSTextView` fills it.
    /// AppKit's colour at full strength (it was 45 % of it), the unemphasized
    /// grey in a window without the focus; and a change of the window's
    /// focus paints what is selected again, and nothing else.
    func testTheSelectionIsAppKitsColourForTheWindowsFocus() throws {
        XCTAssertEqual(TextSelection.fill(focused: true), .selectedTextBackgroundColor)
        XCTAssertEqual(TextSelection.fill(focused: false), .unemphasizedSelectedTextBackgroundColor)
        let (session, node) = laidOut("Alpha beta gamma")
        defer { session.destroy() }
        let p = session.presenter
        let other = NodeView(id: 2, kind: "text", presenter: p)
        other.frame = NSRect(x: 0, y: 30, width: 380, height: 20)
        other.props = ["text": "Another paragraph"]
        p.root.addSubview(other); p.views[2] = other
        p.selection.begin(node, event: mouse(.leftMouseDown, node.convert(NSPoint(x: 5, y: 10), to: nil), clicks: 3))
        XCTAssertEqual(p.selection.selectedText(), "Alpha beta gamma")

        // Compare painted colours through the same capture path: AppKit's
        // HDR colour conversion can differ from usingColorSpace's components.
        let space = try glyph(node, 5)
        let swatch = Swatch(frame: NSRect(x: 0, y: 60, width: 10, height: 10))
        p.root.addSubview(swatch)
        for appearance in [NSAppearance.Name.aqua, .darkAqua] {
            window.appearance = NSAppearance(named: appearance)
            swatch.color = TextSelection.fill(focused: PageFacts.hasFocus(window))
            let fill = try XCTUnwrap(Capture.picture(of: swatch)?.paintedColorAt(x: 2, y: 2))
            let rep = try XCTUnwrap(Capture.picture(of: node))
            let scale = CGFloat(rep.pixelsWide) / rep.size.width
            let drawn = try XCTUnwrap(rep.sRGBColorAt(x: Int((space.x + space.width / 2) * scale), y: Int(10 * scale)))
            XCTAssertEqual(drawn.alphaComponent, 1, accuracy: 0.01, "at full strength: the page does not show through it")
            for (got, want) in [(drawn.redComponent, fill.redComponent), (drawn.greenComponent, fill.greenComponent), (drawn.blueComponent, fill.blueComponent)] {
                XCTAssertEqual(got, want, accuracy: 0.01, "\(appearance): \(drawn) is not \(fill)")
            }
        }

        // A layer that has displayed needs no display until something asks.
        let selected = try XCTUnwrap(node.layer), unselected = try XCTUnwrap(other.layer)
        for name in [NSWindow.didResignKeyNotification, NSWindow.didBecomeKeyNotification] {
            selected.displayIfNeeded(); unselected.displayIfNeeded()
            XCTAssertFalse(selected.needsDisplay() || unselected.needsDisplay())
            NotificationCenter.default.post(name: name, object: window)
            XCTAssertTrue(selected.needsDisplay(), "the selected paragraph is painted again when the window's focus may have changed")
            XCTAssertFalse(unselected.needsDisplay(), "a paragraph without a selection is not")
        }
    }

    /// A paragraph in a fixed literal colour whose ancestor carries a `light-dark()` underline must repaint
    /// its unselected underline when `window.appearance` switches to dark.
    func testFixedColorParagraphRepaintsAncestorsSchemeUnderlineOnAppearanceChange() throws {
        let (session, _) = laidOut("")
        defer { session.destroy() }
        let p = session.presenter
        window.setContentSize(NSSize(width: 900, height: 120))
        let pair: [[Int]] = [[0, 0, 220, 255], [0, 220, 0, 255]]
        p.apply(wireBatch([
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view",
             "style": ["text_color": pair, "text_decoration_line": "underline"]],
            ["op": "create", "id": 4, "kind": "text",
             "props": ["text": "████ ████"],
             "style": ["font_size": 16.0, "line_height": "20px", "text_color": [255, 0, 0, 255]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "roots", "ids": [2]],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 900, "h": 120],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 860, "h": 20],
            ["op": "frame", "id": 4, "x": 0, "y": 0, "w": 860, "h": 20],
        ]))
        let node = try XCTUnwrap(p.views[4])
        XCTAssertTrue(node.rastersText)
        func shows() -> Bool {
            window.displayIfNeeded(); p.pump()
            guard let surface = node.textRaster, !node.textRasterUsesStrips, !node.needsTextRaster else { return false }
            return (node.textRasterOverflowLayer ?? node.layer)?.contents as? IOSurface === surface
        }
        func sampleUnderline() throws -> NSColor {
            let space = try glyph(node, 4)
            let baseline = node.paragraphBox().minY + (try XCTUnwrap(node.paragraphLayout())).baselines[0].rounded()
            let rep = try XCTUnwrap(Capture.picture(of: node))
            let scale = CGFloat(rep.pixelsWide) / rep.size.width
            let samples = stride(from: baseline, to: baseline + 5, by: 0.5).compactMap {
                rep.sRGBColorAt(x: Int((space.x + space.width / 2) * scale), y: Int($0 * scale))
            }
            return try XCTUnwrap(samples.max(by: { $0.alphaComponent < $1.alphaComponent }))
        }
        window.appearance = NSAppearance(named: .aqua)
        waitFor("light surface", shows)
        let light = try sampleUnderline()
        XCTAssertGreaterThan(light.blueComponent, 0.6, "light underline is blue: \(light)")
        XCTAssertLessThan(light.greenComponent, 0.3, "light underline is blue: \(light)")

        window.appearance = NSAppearance(named: .darkAqua)
        waitFor("dark surface repainted after appearance change", shows)
        let dark = try sampleUnderline()
        XCTAssertGreaterThan(dark.greenComponent, 0.6, "dark underline repainted to green: \(dark)")
        XCTAssertLessThan(dark.blueComponent, 0.3, "dark underline repainted to green: \(dark)")
    }
}

private final class Swatch: NSView {
    var color = NSColor.clear { didSet { needsDisplay = true } }
    override func draw(_ dirtyRect: NSRect) { color.setFill(); bounds.fill() }
}
#endif
