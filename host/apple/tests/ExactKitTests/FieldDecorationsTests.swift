#if os(macOS)
import AppKit
import XCTest
import ExactCore
@testable import ExactKit
@testable import ExactMarkdown

/// LLP 1114.007: a textarea's decorations paint over its TextKit 2 layout
/// (rendering attributes, and lines the field draws), never in its storage;
/// `rangeFrame` reads the field's own layout.
final class FieldDecorationsTests: XCTestCase {
    private var window: NSWindow!
    private var session: ExactSession!
    override func setUp() { _ = NSApplication.shared }
    override func tearDown() { window?.close(); session?.destroy(); window = nil; session = nil }

    // Style rows by kernel style id: text_color 75, background_color 47, text_decoration_line 71.
    private let styles = ##"{"mention":[[75,"#0000ff"],[71,"underline"]],"tag":[[47,"#ffff00"]]}"##
    private func record(_ value: String, _ spans: [(String, Int, Int)]) throws -> String {
        let spans = spans.map { ["name": $0.0, "start": $0.1, "end": $0.2] as [String: Any] }
        return String(decoding: try JSONSerialization.data(withJSONObject: ["value": value, "spans": spans]), as: UTF8.self)
    }
    private func fixture(_ value: String, record: String) throws -> (Presenter, NodeView, TextArea) {
        session = ExactApp.shared.makeSession(label: "decorations-test")
        let presenter = session.presenter
        presenter.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "textarea", "props": ["id": "composer", "value": value, "decorations": record, "decorationStyles": styles], "handlers": ["input"]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 300],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 200],
        ]))
        let node = try XCTUnwrap(presenter.views[2]), field = try XCTUnwrap(node.textArea as? TextArea)
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = presenter.viewport
        window.makeFirstResponder(field)
        node.restyleDecorations()
        return (presenter, node, field)
    }
    private func painted(_ field: TextArea, at offset: Int) -> [NSAttributedString.Key: Any] {
        guard let manager = field.textLayoutManager, let content = manager.textContentManager,
              let at = content.location(content.documentRange.location, offsetBy: offset) else { return [:] }
        var found: [NSAttributedString.Key: Any] = [:]
        manager.enumerateRenderingAttributes(from: content.documentRange.location, reverse: false) { _, attributes, range in
            if range.contains(at) { found = attributes; return false }
            return true
        }
        return found
    }

    func testScrollMetricsFollowTheTextareaBeforeItScrolls() throws {
        let value = Array(repeating: "many lines to scroll", count: 70).joined(separator: "\n")
        let (p, node, _) = try fixture(value, record: record(value, []))
        let narrow = try XCTUnwrap(p.textareaScrollMetrics(2))
        XCTAssertGreaterThan(narrow[3], narrow[5])
        XCTAssertEqual(narrow[0], 0)
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 0, "y": 0, "w": 350, "h": 240]]))
        let wide = try XCTUnwrap(p.textareaScrollMetrics(2))
        XCTAssertGreaterThan(wide[4], narrow[4])
        XCTAssertGreaterThan(wide[5], narrow[5])
        node.isHidden = true
        XCTAssertNil(p.textareaScrollMetrics(2))
    }

    /// A range's box is its text's (the font's content area at the
    /// baseline TextKit lays the line on), not the line's, which a tall
    /// line height grows: the grammar's, as Chrome and Linux answer
    /// (theme2's 22:27 ruling). The baseline is read here from the layout
    /// fragment's line, apart from the reader's segment, on a hard line and
    /// on a soft-wrapped one; an empty last line's caret is its own line's.
    func testRangeFrameIsTheTextsBoxUnderATallLine() throws {
        let value = "abc def\nghi and a line long enough to wrap in the field at least once\n"
        let (p, _, field) = try fixture(value, record: record(value, []))
        let storage = try XCTUnwrap(field.textStorage)
        let face = try XCTUnwrap(storage.attribute(.font, at: 0, effectiveRange: nil) as? NSFont ?? field.font)
        let (ascent, descent) = CSSLineBox.content(face as CTFont, scale: field.window?.backingScaleFactor ?? 1)
        let manager = try XCTUnwrap(field.textLayoutManager), content = try XCTUnwrap(manager.textContentManager)
        // The viewport top of the text box on the line holding `offset`.
        func expected(_ offset: Int) throws -> CGFloat {
            let at = try XCTUnwrap(content.location(content.documentRange.location, offsetBy: offset))
            manager.ensureLayout(for: content.documentRange)
            let fragment = try XCTUnwrap(manager.textLayoutFragment(for: at))
            let local = content.offset(from: try XCTUnwrap(fragment.rangeInElement.location as NSTextLocation?), to: at)
            let line = try XCTUnwrap(fragment.textLineFragments.first { NSLocationInRange(local, $0.characterRange) || local == NSMaxRange($0.characterRange) } ?? fragment.textLineFragments.last)
            let baseline = fragment.layoutFragmentFrame.minY + line.typographicBounds.minY + line.glyphOrigin.y
            let origin = field.textContainerOrigin
            return InspectionGeometry.box(CGRect(x: 0, y: baseline - ascent + origin.y, width: 1, height: 1), of: field, viewport: p.viewport).minY
        }
        for tall in [false, true] {
            if tall {
                let style = NSMutableParagraphStyle(); style.minimumLineHeight = 40; style.maximumLineHeight = 40
                storage.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: value.utf16.count))
                field.layoutSubtreeIfNeeded()
            }
            let caret = try XCTUnwrap(p.rangeFrame(2, start: 1, end: 1)), word = try XCTUnwrap(p.rangeFrame(2, start: 0, end: 3))
            XCTAssertEqual(caret.width, 0)
            XCTAssertEqual(caret.height, ascent + descent, accuracy: 0.01, "tall \(tall): \(caret)")
            XCTAssertEqual(word.height, ascent + descent, accuracy: 0.01, "tall \(tall): \(word)")
            XCTAssertEqual(caret.minY, try expected(1), accuracy: 0.5, "tall \(tall): on line 1's baseline")
            XCTAssertEqual(word.minY, caret.minY, accuracy: 0.01)
            // The last word of the wrapped line, and the last empty line.
            let wrapped = value.utf16.count - 6, end = value.utf16.count
            let late = try XCTUnwrap(p.rangeFrame(2, start: UInt32(wrapped), end: UInt32(wrapped)))
            XCTAssertEqual(late.minY, try expected(wrapped), accuracy: 0.5, "tall \(tall): a wrapped line's baseline")
            XCTAssertGreaterThan(late.minY, caret.minY + (tall ? 70 : 25), "below the hard break and the wrap")
            let last = try XCTUnwrap(p.rangeFrame(2, start: UInt32(end), end: UInt32(end)))
            XCTAssertGreaterThan(last.minY, late.minY, "the empty last line")
            XCTAssertEqual(last.height, ascent + descent, accuracy: 0.01)
        }
    }

    func testSpansPaintAsRenderingAttributesAndLeaveTheStorageAndUndoAlone() throws {
        let value = "hi @alice #art"
        let (_, node, field) = try fixture(value, record: record(value, [("mention", 3, 9), ("tag", 10, 14)]))
        let storage = try XCTUnwrap(field.textStorage)
        let ink = storage.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NSColor
        XCTAssertEqual(storage.attribute(.foregroundColor, at: 4, effectiveRange: nil) as? NSColor, ink, "the storage keeps the field's ink")
        XCTAssertNil(storage.attribute(.underlineStyle, at: 4, effectiveRange: nil))
        let mention = painted(field, at: 4)
        XCTAssertEqual((mention[.foregroundColor] as? NSColor)?.usingColorSpace(.sRGB)?.blueComponent, 1)
        XCTAssertEqual(field.decorations?.drawsLines, true, "TextKit 2 draws no rendering-attribute underline: the field draws it")
        XCTAssertNotNil(painted(field, at: 11)[.backgroundColor])
        XCTAssertTrue(painted(field, at: 1).isEmpty)
        XCTAssertEqual(field.string, value)
        XCTAssertFalse(field.undoManager?.canUndo ?? false, "painting makes no undo step")
        XCTAssertNil(field.typingAttributes[.underlineStyle])
        let state = try XCTUnwrap((node.textArea as? TextArea)?.decorations?.state)
        XCTAssertEqual(state["provisional"] as? Bool, false)
        XCTAssertEqual((state["spans"] as? [[String: Any]])?.count, 2)
    }

    func testTypingReconcilesProvisionallyAndCompositionIsNotRestyled() throws {
        let value = "hi @alice"
        let (_, node, field) = try fixture(value, record: record(value, [("mention", 3, 9)]))
        field.setSelectedRange(NSRange(location: 0, length: 0))
        field.insertText("!", replacementRange: NSRange(location: NSNotFound, length: 0))
        node.restyleDecorations()
        let decorations = try XCTUnwrap(field.decorations)
        XCTAssertEqual(decorations.state["provisional"] as? Bool, true)
        XCTAssertEqual(((decorations.state["spans"] as? [[String: Any]])?.first)?["start"] as? Int, 4)
        XCTAssertNotNil(painted(field, at: 5)[.foregroundColor])
        field.setSelectedRange(NSRange(location: field.string.utf16.count, length: 0))
        field.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
        let before = decorations.state["source"] as? String
        node.props["decorations"] = try record(field.string, [])
        node.restyleDecorations()
        XCTAssertEqual(decorations.state["source"] as? String, before, "marked text is not restyled")
        XCTAssertNil(node.presenter?.rangeFrame(2, start: 0, end: 1), "no range is read while text is marked")
        field.unmarkText(); node.restyleDecorations()
        XCTAssertEqual(decorations.state["source"] as? String, field.string)
        XCTAssertTrue(painted(field, at: 5).isEmpty)
    }

    func testRangeFrameIsTheCaretWhenCollapsedAndTheUnionOtherwise() throws {
        let value = "hi @alice and more text that wraps onto the next line of the field"
        let (presenter, _, _) = try fixture(value, record: record(value, []))
        let caret = try XCTUnwrap(presenter.rangeFrame(2, start: 3, end: 3))
        XCTAssertEqual(caret.width, 0)
        XCTAssertGreaterThan(caret.height, 8)
        let word = try XCTUnwrap(presenter.rangeFrame(2, start: 3, end: 9))
        XCTAssertGreaterThan(word.width, 20)
        XCTAssertEqual(word.minX, caret.minX, accuracy: 0.5)
        let all = try XCTUnwrap(presenter.rangeFrame(2, start: 0, end: UInt32(value.utf16.count)))
        XCTAssertGreaterThan(all.height, word.height * 1.5, "a wrapped range is the union of its lines")
        XCTAssertNil(presenter.rangeFrame(2, start: 0, end: UInt32(value.utf16.count + 1)))
        XCTAssertNil(presenter.rangeFrame(2, start: 5, end: 3))
    }

    /// A `wavy` line, or a thickness of its own, is one native underline attributes cannot draw: a
    /// plain textarea draws it under its laid-out text, and its storage holds no underline. A solid
    /// line at the font's thickness stays the native attribute.
    func testAWavyLineIsDrawnUnderTheTextareasTextNotStored() throws {
        session = ExactApp.shared.makeSession(label: "field-lines-test")
        let p = session.presenter
        let red: [Double] = [255, 0, 0, 255]
        func lined(_ style: String) -> [String: Any] {
            ["font_size": 20.0, "text_decoration_line": "underline", "text_decoration_style": style,
             "text_decoration_thickness": 3.0, "text_decoration_color": red]
        }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "textarea", "props": ["value": "Lined words"], "style": lined("wavy")],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 300],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 200],
        ]))
        let node = try XCTUnwrap(p.views[2]), field = try XCTUnwrap(node.textArea as? TextArea)
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        XCTAssertEqual(node.fieldDrawnLines(currentColor: .black)?.underline?.style, .wavy)
        XCTAssertNil(field.textStorage?.attribute(.underlineStyle, at: 0, effectiveRange: nil))
        let rep = try XCTUnwrap(field.bitmapImageRepForCachingDisplay(in: field.bounds))
        field.cacheDisplay(in: field.bounds, to: rep)
        var reds = 0
        for y in 0..<rep.pixelsHigh {
            for x in 0..<rep.pixelsWide {
                guard let c = rep.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { continue }
                if c.redComponent > 0.8, c.greenComponent < 0.3, c.blueComponent < 0.3 { reds += 1 }
            }
        }
        XCTAssertGreaterThan(reds, 0, "the field draws its wavy line")
        p.apply(wireBatch([["op": "style", "id": 2, "style": lined("solid").merging(["text_decoration_thickness": "auto"]) { _, new in new }]]))
        XCTAssertNil(node.fieldDrawnLines(currentColor: .black))
        XCTAssertEqual(field.textStorage?.attribute(.underlineStyle, at: 0, effectiveRange: nil) as? Int, NSUnderlineStyle.single.rawValue)
    }

    /// A password keeps its `wavy` line while it is edited via `EditorLinesView` over AppKit's
    /// secure field editor; the overlay detaches on blur, field replacement, and style clear.
    func testAPasswordsWavyLineIsDrawnWhileItIsEdited() throws {
        session = ExactApp.shared.makeSession(label: "secure-field-lines-test")
        let p = session.presenter
        let lined: [String: Any] = ["font_size": 20.0, "text_decoration_line": "underline", "text_decoration_style": "wavy",
                                    "text_decoration_thickness": 3.0, "text_decoration_color": [255.0, 0, 0, 255],
                                    "looks": ["focus_visible": ["border_color": [0.0, 0, 255, 255]]]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "input", "props": ["type": "password", "value": "hunter22"], "style": lined],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 300],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 40],
        ]))
        let field = try XCTUnwrap(p.views[2]?.field as? NSSecureTextField)
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        XCTAssertTrue(window.makeFirstResponder(field))
        let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
        XCTAssertFalse(editor is FieldEditor, "AppKit's secure editor")
        let lines = try XCTUnwrap(editor.subviews.lazy.compactMap { $0 as? EditorLinesView }.first)
        let rep = try XCTUnwrap(lines.bitmapImageRepForCachingDisplay(in: lines.bounds))
        lines.cacheDisplay(in: lines.bounds, to: rep)
        var reds = 0
        for y in 0..<rep.pixelsHigh {
            for x in 0..<rep.pixelsWide {
                guard let c = rep.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { continue }
                if c.redComponent > 0.8, c.greenComponent < 0.3, c.blueComponent < 0.3 { reds += 1 }
            }
        }
        XCTAssertGreaterThan(reds, 0, "the line under the bullets")
        // Blurring detaches EditorLinesView from NSWindow's shared secure field editor.
        XCTAssertTrue(window.makeFirstResponder(nil))
        XCTAssertFalse(editor.subviews.contains { $0 is EditorLinesView }, "blur removes EditorLinesView from the shared secure editor")
        // Switching `type` away from `"password"` while focused also detaches EditorLinesView.
        XCTAssertTrue(window.makeFirstResponder(field))
        XCTAssertTrue(editor.subviews.contains { $0 is EditorLinesView })
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["type": "text"], "clear": []]]))
        XCTAssertFalse(editor.subviews.contains { $0 is EditorLinesView }, "replacing the password field removes EditorLinesView")
        // Switching back to `"password"`, clearing the decoration removes the view cleanly.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["type": "password"], "clear": []]]))
        let secure = try XCTUnwrap(p.views[2]?.field as? NSSecureTextField)
        XCTAssertTrue(window.makeFirstResponder(secure))
        let secureEditor = try XCTUnwrap(secure.currentEditor() as? NSTextView)
        XCTAssertTrue(secureEditor.subviews.contains { $0 is EditorLinesView })
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["font_size": 20.0]]]))
        XCTAssertFalse(secureEditor.subviews.contains { $0 is EditorLinesView }, "no line, no view")
    }

    /// A plain single-line input draws its custom `wavy` line while focused via `EditorLinesView`
    /// while `FieldEditor` remains on TextKit 2 (`textLayoutManager != nil`).
    func testAPlainInputsWavyLineDrawsWhileKeepingFieldEditorOnTextKit2() throws {
        session = ExactApp.shared.makeSession(label: "plain-field-lines-tk2-test")
        let p = session.presenter
        let lined: [String: Any] = ["appearance": "none", "font_size": 20.0, "text_decoration_line": "underline",
                                    "text_decoration_style": "wavy", "text_decoration_thickness": 3.0,
                                    "text_decoration_color": [255.0, 0, 0, 255]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "input", "props": ["type": "text", "value": "Lined input"], "style": lined],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 300],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 40],
        ]))
        let field = try XCTUnwrap(p.views[2]?.field)
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        XCTAssertTrue(window.makeFirstResponder(field))
        let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
        XCTAssertTrue(editor is FieldEditor)
        XCTAssertNotNil(editor.textLayoutManager, "FieldEditor stays on TextKit 2")
        let lines = try XCTUnwrap(editor.subviews.lazy.compactMap { $0 as? EditorLinesView }.first)
        let rep = try XCTUnwrap(lines.bitmapImageRepForCachingDisplay(in: lines.bounds))
        lines.cacheDisplay(in: lines.bounds, to: rep)
        var reds = 0
        for y in 0..<rep.pixelsHigh {
            for x in 0..<rep.pixelsWide {
                guard let c = rep.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { continue }
                if c.redComponent > 0.8, c.greenComponent < 0.3, c.blueComponent < 0.3 { reds += 1 }
            }
        }
        XCTAssertGreaterThan(reds, 0, "wavy underline draws over TextKit 2 FieldEditor")
        XCTAssertNotNil(editor.textLayoutManager, "drawing lines keeps FieldEditor on TextKit 2")
        XCTAssertTrue(window.makeFirstResponder(nil))
        XCTAssertFalse(editor.subviews.contains { $0 is EditorLinesView }, "blur detaches EditorLinesView")
        XCTAssertTrue(window.makeFirstResponder(field))
        XCTAssertTrue(editor.subviews.contains { $0 is EditorLinesView })
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["appearance": "none", "font_size": 20.0]]]))
        XCTAssertFalse(editor.subviews.contains { $0 is EditorLinesView }, "clearing decoration detaches EditorLinesView")
    }

    /// A narrow textarea with a single long wrapped paragraph and wavy underline enumerates only the
    /// laid-out lines overlapping the dirty clip rect (expanded by stroke thickness), not the entire
    /// document.
    func testWavyLineSegmentsAreBoundedToTheVisibleClipOnALongWrappedParagraph() throws {
        session = ExactApp.shared.makeSession(label: "field-lines-viewport-bound")
        let p = session.presenter
        let longParagraph = Array(repeating: "wrappedword", count: 400).joined(separator: " ")
        let lined: [String: Any] = [
            "font_size": 16.0, "text_decoration_line": "underline", "text_decoration_style": "wavy",
            "text_decoration_thickness": 3.0, "text_decoration_color": [255.0, 0, 0, 255],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "textarea", "props": ["value": longParagraph], "style": lined],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 200],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 120, "h": 120],
        ]))
        let node = try XCTUnwrap(p.views[2]), field = try XCTUnwrap(node.textArea as? TextArea)
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 200, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        let manager = try XCTUnwrap(field.textLayoutManager), content = try XCTUnwrap(manager.textContentManager)
        let font = try XCTUnwrap(field.font)
        let lines = try XCTUnwrap(node.fieldDrawnLines(currentColor: .black))
        let reach = try XCTUnwrap(lines.verticalReach(font: font))
        manager.ensureLayout(for: content.documentRange)
        let totalLines = FieldLines.segments(manager, in: content.documentRange, origin: field.fieldTextOrigin).count
        XCTAssertGreaterThan(totalLines, 150, "narrow textarea wraps single paragraph onto many lines")
        let clip = CGRect(x: 0, y: 800, width: 120, height: 120)
        let visible = FieldLines.segments(manager, in: content.documentRange, origin: field.fieldTextOrigin,
                                          clip: clip, verticalReach: reach)
        XCTAssertGreaterThan(visible.count, 0, "dirty slice contains visible lines")
        XCTAssertLessThan(visible.count, 20, "must enumerate only the ~6 lines intersecting the 120pt clip, got \(visible.count)")
        for seg in visible {
            XCTAssertGreaterThanOrEqual(seg.baseline + reach.maxY, clip.minY)
            XCTAssertLessThanOrEqual(seg.baseline + reach.minY, clip.maxY)
        }
    }

    /// A Markdown `textarea` (`markup="markdown"`) draws field `:hover` decorations (both wavy/thick
    /// and plain solid underlines) over its laid-out text without overwriting Markdown storage attributes.
    func testAMarkdownEditorDrawsHoverFieldDecorationsWhilePreservingFormatting() throws {
        ExactMarkdown.install()
        session = ExactApp.shared.makeSession(label: "markdown-field-lines-mac")
        let p = session.presenter
        let hoverWavy: [String: Any] = [
            "text_decoration_line": "underline", "text_decoration_style": "wavy",
            "text_decoration_thickness": 3.0, "text_decoration_color": [255.0, 0, 0, 255],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "textarea",
             "props": ["value": "**Docs**", "markup": "markdown"],
             "style": ["font_size": 20.0, "looks": ["hover": hoverWavy]]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 200],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 120],
        ]))
        let node = try XCTUnwrap(p.views[2]), field = try XCTUnwrap(node.textArea as? TextArea)
        XCTAssertNotNil(field.markup, "Markdown editor installed")
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        func redPixels() throws -> Int {
            let rep = try XCTUnwrap(field.bitmapImageRepForCachingDisplay(in: field.bounds))
            field.cacheDisplay(in: field.bounds, to: rep)
            var count = 0
            for y in 0..<rep.pixelsHigh {
                for x in 0..<rep.pixelsWide {
                    guard let c = rep.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { continue }
                    if c.redComponent > 0.8, c.greenComponent < 0.3, c.blueComponent < 0.3 { count += 1 }
                }
            }
            return count
        }
        XCTAssertEqual(try redPixels(), 0, "no decoration before hover")
        node.lookState(hovered: true)
        XCTAssertTrue(node.drawsFieldLines)
        XCTAssertGreaterThan(try redPixels(), 0, "wavy hover underline draws over Markdown editor text")
        let boldFont = try XCTUnwrap(field.textStorage?.attribute(.font, at: 2, effectiveRange: nil) as? NSFont)
        XCTAssertTrue(boldFont.fontDescriptor.symbolicTraits.contains(.bold), "Markdown bold attribute preserved")
        XCTAssertNil(field.textStorage?.attribute(.underlineStyle, at: 2, effectiveRange: nil), "storage not overwritten")
        // Plain solid auto-thickness underline also draws over the Markdown editor without clobbering storage.
        let hoverSolid: [String: Any] = [
            "text_decoration_line": "underline", "text_decoration_style": "solid",
            "text_decoration_thickness": "auto", "text_decoration_color": [255.0, 0, 0, 255],
        ]
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["font_size": 20.0, "looks": ["hover": hoverSolid]]]]))
        XCTAssertTrue(node.drawsFieldLines)
        XCTAssertGreaterThan(try redPixels(), 0, "solid hover underline draws over Markdown editor text")
        XCTAssertNil(field.textStorage?.attribute(.underlineStyle, at: 2, effectiveRange: nil))
        node.lookState(hovered: false)
        XCTAssertFalse(node.drawsFieldLines)
        XCTAssertEqual(try redPixels(), 0, "leaving hover clears drawn line")
    }

    /// Plain `textarea` and `input` editors reconcile native `text-decoration` attributes after
    /// `unmarkText()`, edit notifications, and `FieldEditor` undo/redo notifications.
    func testPlainFieldDecorationsReconcileOnUnmarkEditAndUndo() throws {
        session = ExactApp.shared.makeSession(label: "field-deco-sync-mac")
        let p = session.presenter
        let hoverUnderline: [String: Any] = ["text_decoration_line": "underline", "text_decoration_style": "solid"]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "textarea", "props": ["value": ""],
             "style": ["font_size": 16.0, "looks": ["hover": hoverUnderline]]],
            ["op": "create", "id": 3, "kind": "input", "props": ["value": "Docs"],
             "style": ["font_size": 16.0, "looks": ["hover": hoverUnderline]]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 200],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 280, "h": 80],
            ["op": "frame", "id": 3, "x": 0, "y": 90, "w": 280, "h": 32],
        ]))
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport

        // 1. Plain textarea: unmarkText() catches up decoration deferred while IME text was marked,
        // and textDidChange(_:) reconciles missing or stale storage attributes after edits/undo.
        let taNode = try XCTUnwrap(p.views[2]), ta = try XCTUnwrap(taNode.textArea as? TextArea)
        XCTAssertTrue(window.makeFirstResponder(ta))
        ta.setMarkedText("Docs", selectedRange: NSRange(location: 4, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertTrue(ta.hasMarkedText())
        taNode.lookState(hovered: true)
        ta.unmarkText()
        XCTAssertFalse(ta.hasMarkedText())
        let taStorage = try XCTUnwrap(ta.textStorage)
        XCTAssertEqual(taStorage.attribute(.underlineStyle, at: 0, effectiveRange: nil) as? Int, NSUnderlineStyle.single.rawValue,
                       "unmarkText() must apply hover underline deferred during composition")
        taStorage.removeAttribute(.underlineStyle, range: NSRange(location: 0, length: taStorage.length))
        taNode.textDidChange(Notification(name: NSText.didChangeNotification, object: ta))
        XCTAssertEqual(taStorage.attribute(.underlineStyle, at: 0, effectiveRange: nil) as? Int, NSUnderlineStyle.single.rawValue,
                       "textDidChange() must restore hover underline if undo/paste drops it")
        taNode.lookState(hovered: false)
        taStorage.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue, range: NSRange(location: 0, length: taStorage.length))
        taNode.textDidChange(Notification(name: NSText.didChangeNotification, object: ta))
        XCTAssertNil(taStorage.attribute(.underlineStyle, at: 0, effectiveRange: nil),
                     "textDidChange() must strip stale underline restored by undo after leaving hover")

        // 2. Plain input: controlTextDidChange(_:) and FieldEditor's undo/redo observer sync decoration.
        let inNode = try XCTUnwrap(p.views[3]), field = try XCTUnwrap(inNode.field)
        XCTAssertTrue(window.makeFirstResponder(field))
        let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
        XCTAssertTrue(editor is FieldEditor)
        let inStorage = try XCTUnwrap(editor.textStorage)
        inNode.lookState(hovered: true)
        XCTAssertEqual(inStorage.attribute(.underlineStyle, at: 0, effectiveRange: nil) as? Int, NSUnderlineStyle.single.rawValue)
        inStorage.removeAttribute(.underlineStyle, range: NSRange(location: 0, length: inStorage.length))
        inNode.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification, object: field))
        XCTAssertEqual(inStorage.attribute(.underlineStyle, at: 0, effectiveRange: nil) as? Int, NSUnderlineStyle.single.rawValue,
                       "controlTextDidChange() must restore hover underline on active field editor")
        inNode.lookState(hovered: false)
        inStorage.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue, range: NSRange(location: 0, length: inStorage.length))
        let manager = try XCTUnwrap(editor.undoManager)
        NotificationCenter.default.post(name: .NSUndoManagerDidUndoChange, object: manager)
        XCTAssertNil(inStorage.attribute(.underlineStyle, at: 0, effectiveRange: nil),
                     "FieldEditor undo observer must strip stale underline after leaving hover")
        inNode.lookState(hovered: true)
        inStorage.removeAttribute(.underlineStyle, range: NSRange(location: 0, length: inStorage.length))
        NotificationCenter.default.post(name: .NSUndoManagerDidRedoChange, object: manager)
        XCTAssertEqual(inStorage.attribute(.underlineStyle, at: 0, effectiveRange: nil) as? Int, NSUnderlineStyle.single.rawValue,
                       "FieldEditor redo observer must restore active hover underline")
    }

    /// Hovering an ancestor with `:hover text-decoration="underline red 3px"` draws the ancestor's
    /// underline on an in-flow `input` while preserving a stroke the field itself adds, and stops
    /// at an out-of-flow (`position="absolute"`) `input`.
    func testParentHoverUnderlineReachesInFlowFieldAndPreservesOwnStroke() throws {
        session = ExactApp.shared.makeSession(label: "field-ancestor-deco-mac")
        let p = session.presenter
        let parentHover: [String: Any] = [
            "text_decoration_line": "underline", "text_decoration_style": "solid",
            "text_decoration_thickness": 3.0, "text_decoration_color": [255.0, 0, 0, 255],
        ]
        let childHover: [String: Any] = [
            "text_decoration_line": "line-through", "text_decoration_style": "solid",
            "text_decoration_color": [0.0, 0, 255, 255],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["looks": ["hover": parentHover]]],
            ["op": "create", "id": 2, "kind": "input", "props": ["value": "Docs"],
             "style": ["appearance": "none", "font_size": 20.0, "looks": ["hover": childHover]]],
            ["op": "create", "id": 3, "kind": "input", "props": ["value": "Float"],
             "style": ["appearance": "none", "position_type": "absolute", "font_size": 20.0]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 140],
            ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 240, "h": 40],
            ["op": "frame", "id": 3, "x": 10, "y": 70, "w": 240, "h": 40],
        ]))
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 140), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        let parent = try XCTUnwrap(p.views[1])
        let inflow = try XCTUnwrap(p.views[2]), inflowField = try XCTUnwrap(inflow.field)
        let floating = try XCTUnwrap(p.views[3])

        XCTAssertFalse(inflow.drawsFieldLines)
        XCTAssertFalse(floating.drawsFieldLines)

        // Hover parent: in-flow field draws parent's 3pt red underline; out-of-flow stops it.
        p.setHoverPath([parent])
        let drawn = try XCTUnwrap(inflow.fieldDrawnLines(currentColor: inflow.fieldInk))
        XCTAssertNotNil(drawn.underline, "in-flow input receives parent's 3pt hover underline")
        XCTAssertNil(drawn.strike)
        XCTAssertFalse(floating.drawsFieldLines, "out-of-flow input stops parent's hover underline")

        // Hover in-flow field too: keeps parent's 3pt red underline while adding its own blue strike.
        p.setHoverPath([inflow, parent])
        XCTAssertNotNil(inflow.fieldDrawnLines(currentColor: inflow.fieldInk)?.underline)
        XCTAssertEqual(inflowField.attributedStringValue.attribute(.strikethroughStyle, at: 0, effectiveRange: nil) as? Int,
                       NSUnderlineStyle.single.rawValue, "field preserves its own line-through alongside parent underline")

        // Leaving parent clears both strokes.
        p.setHoverPath([])
        XCTAssertFalse(inflow.drawsFieldLines)
        XCTAssertNil(inflowField.attributedStringValue.attribute(.strikethroughStyle, at: 0, effectiveRange: nil))
    }

    /// A wrapper moved out of a parent whose underline reached its input takes the line off the input.
    func testAWrapperLeavingADecoratedParentTakesItsInputsLineOff() throws {
        session = ExactApp.shared.makeSession(label: "field-deco-move-mac")
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["text_decoration_line": "underline"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "create", "id": 5, "kind": "input", "props": ["value": "Docs"], "style": ["appearance": "none"]],
            ["op": "children", "id": 4, "ids": [5]], ["op": "children", "id": 2, "ids": [4]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 140],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 60],
            ["op": "frame", "id": 3, "x": 0, "y": 70, "w": 300, "h": 60],
            ["op": "frame", "id": 4, "x": 0, "y": 0, "w": 300, "h": 60],
            ["op": "frame", "id": 5, "x": 10, "y": 10, "w": 240, "h": 40],
        ]))
        let field = try XCTUnwrap(p.views[5]?.field)
        XCTAssertEqual(field.attributedStringValue.attribute(.underlineStyle, at: 0, effectiveRange: nil) as? Int,
                       NSUnderlineStyle.single.rawValue)
        p.apply(wireBatch([["op": "children", "id": 2, "ids": []], ["op": "children", "id": 3, "ids": [4]]]))
        XCTAssertNil(field.attributedStringValue.attribute(.underlineStyle, at: 0, effectiveRange: nil))
    }

    /// An input's `text-underline-offset` moves its underline. `NSUnderlineStyle` has no offset, so
    /// the field draws the line, its top the offset below the baseline (CSS Text Decoration 4 §2.5).
    func testAnInputsUnderlineOffsetIsDrawnByTheField() throws {
        session = ExactApp.shared.makeSession(label: "field-deco-offset-mac")
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "input", "props": ["value": "Docs"],
             "style": ["appearance": "none", "font_size": 20.0, "text_decoration_line": "underline", "text_underline_offset": 8.0]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 60],
            ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 240, "h": 40],
        ]))
        let node = try XCTUnwrap(p.views[2]), field = try XCTUnwrap(node.field)
        XCTAssertNil(field.attributedStringValue.attribute(.underlineStyle, at: 0, effectiveRange: nil))
        let lines = try XCTUnwrap(node.fieldDrawnLines(currentColor: node.fieldInk))
        XCTAssertEqual(lines.underlineOffset, .fixed(px: 8, pct: 0))
        let reach = try XCTUnwrap(lines.verticalReach(font: try XCTUnwrap(field.font)))
        XCTAssertEqual(reach.minY, 8, accuracy: 0.001)
    }

    /// The field's own `currentcolor` line is its ink, unresolved, so a dynamic colour follows the
    /// appearance it is drawn in; an ancestor's line with no colour above it is `CanvasText`, not the
    /// field's ink.
    func testAFieldsOwnCurrentColorLineStaysDynamicAndAnAncestorsIsCanvasText() throws {
        session = ExactApp.shared.makeSession(label: "field-deco-color-mac")
        let p = session.presenter
        p.apply(wireBatch([
            // Light whatever the machine's appearance, so the root's `CanvasText` is black.
            ["op": "create", "id": 1, "kind": "view", "style": ["color_scheme": "light", "text_decoration_line": "line-through"]],
            ["op": "create", "id": 2, "kind": "input", "props": ["value": "Docs"],
             "style": ["appearance": "none", "text_decoration_line": "underline"]],
            ["op": "create", "id": 3, "kind": "input", "props": ["value": "Docs"],
             "style": ["appearance": "none", "text_color": [255.0, 0, 0, 255]]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 140],
            ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 240, "h": 40],
            ["op": "frame", "id": 3, "x": 10, "y": 70, "w": 240, "h": 40],
        ]))
        let own = try XCTUnwrap(p.views[2]?.field), red = try XCTUnwrap(p.views[3]?.field)
        XCTAssertEqual(own.attributedStringValue.attribute(.underlineColor, at: 0, effectiveRange: nil) as? NSColor,
                       SystemColor.canvasText, "the field's own ink, the dynamic colour itself")
        let struck = try XCTUnwrap((red.attributedStringValue.attribute(.strikethroughColor, at: 0, effectiveRange: nil) as? NSColor)?
            .usingColorSpace(.sRGB))
        XCTAssertLessThan(struck.redComponent, 0.5, "the root's CanvasText, not the field's red")
    }

    /// A field keeps its ancestors' line colours resolved: they resolve again when the decorating
    /// box's scheme changes, though the field keeps its own, and when the accent above it changes.
    func testAnAncestorsLineTakesItsColourAgainWhenItsSchemeOrAccentChanges() throws {
        session = ExactApp.shared.makeSession(label: "field-deco-recolor-mac")
        let p = session.presenter
        let tint: [String: Any] = ["sys": "@tint", "c": [[0, 136, 255, 255], [0, 145, 255, 255]]]
        let red: [Any] = [255.0, 0, 0, 255], blue: [Any] = [0.0, 0, 255, 255]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["color_scheme": "light", "text_decoration_line": "underline"]],
            ["op": "create", "id": 3, "kind": "view", "style": ["color_scheme": "light"]],
            ["op": "create", "id": 4, "kind": "input", "props": ["value": "Docs"], "style": ["appearance": "none", "text_color": red]],
            ["op": "create", "id": 5, "kind": "view", "style": ["accent_color": red]],
            ["op": "create", "id": 6, "kind": "view", "style": ["text_decoration_line": "underline", "text_decoration_color": tint]],
            ["op": "create", "id": 7, "kind": "input", "props": ["value": "Docs"], "style": ["appearance": "none"]],
            ["op": "children", "id": 3, "ids": [4]], ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 6, "ids": [7]], ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 1, "ids": [2, 5]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 140],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 60],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 300, "h": 60],
            ["op": "frame", "id": 4, "x": 10, "y": 10, "w": 240, "h": 40],
            ["op": "frame", "id": 5, "x": 0, "y": 70, "w": 300, "h": 60],
            ["op": "frame", "id": 6, "x": 0, "y": 0, "w": 300, "h": 60],
            ["op": "frame", "id": 7, "x": 10, "y": 10, "w": 240, "h": 40],
        ]))
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 140), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        let pinned = try XCTUnwrap(p.views[4]?.field), accented = try XCTUnwrap(p.views[7]?.field)
        /// Whether `field`'s underline is `rgb`, each channel 0 to 1.
        func underlined(_ field: NSTextField, _ rgb: [CGFloat]) -> Bool {
            guard let c = (field.attributedStringValue.attribute(.underlineColor, at: 0, effectiveRange: nil) as? NSColor)?
                .usingColorSpace(.sRGB) else { return false }
            return zip([c.redComponent, c.greenComponent, c.blueComponent], rgb).allSatisfy { abs($0 - $1) < 0.02 }
        }
        XCTAssertTrue(underlined(pinned, [0, 0, 0]), "a light box's CanvasText")
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["color_scheme": "dark", "text_decoration_line": "underline"]]]))
        XCTAssertFalse(try XCTUnwrap(p.views[4]).drawsDark, "the field keeps its light scheme")
        waitFor("the line in the dark box's CanvasText") { underlined(pinned, [1, 1, 1]) }

        XCTAssertTrue(underlined(accented, [1, 0, 0]), "the accent above the box")
        p.apply(wireBatch([["op": "style", "id": 5, "style": ["accent_color": blue]]]))
        waitFor("the line in the new accent") { underlined(accented, [0, 0, 1]) }
    }

    /// A line and a focus ring in `AccentColor` keep resolved colours, so they take the accent
    /// above them again as it changes: an ancestor's, the box's own, and that of the box a live
    /// window moves it under.
    func testALineAndAFocusRingInTheAccentFollowItAsItChangesAndMoves() throws {
        session = ExactApp.shared.makeSession(label: "accent-line-ring-mac")
        let p = session.presenter
        let tint: [String: Any] = ["sys": "@tint", "c": [[0, 136, 255, 255], [0, 145, 255, 255]]]
        let red: [Any] = [255.0, 0, 0, 255], green: [Any] = [0.0, 255, 0, 255], blue: [Any] = [0.0, 0, 255, 255]
        let decorated: [String: Any] = [
            "text_decoration_line": "underline", "text_decoration_color": tint,
            "looks": ["focus_visible": ["outline_style": "solid", "outline_width": 2.0, "outline_color": tint]],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["accent_color": red]],
            ["op": "create", "id": 3, "kind": "view", "style": ["accent_color": green]],
            ["op": "create", "id": 4, "kind": "view", "style": decorated],
            ["op": "create", "id": 5, "kind": "input", "props": ["value": "Docs"], "style": ["appearance": "none"]],
            ["op": "children", "id": 4, "ids": [5]], ["op": "children", "id": 2, "ids": [4]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 140],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 60],
            ["op": "frame", "id": 3, "x": 0, "y": 70, "w": 300, "h": 60],
            ["op": "frame", "id": 4, "x": 0, "y": 0, "w": 300, "h": 60],
            ["op": "frame", "id": 5, "x": 10, "y": 10, "w": 240, "h": 40],
        ]))
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 140), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        let box = try XCTUnwrap(p.views[4]), field = try XCTUnwrap(p.views[5]?.field)
        func near(_ color: NSColor?, _ rgb: [CGFloat]) -> Bool {
            guard let c = color?.usingColorSpace(.sRGB) else { return false }
            return zip([c.redComponent, c.greenComponent, c.blueComponent], rgb).allSatisfy { abs($0 - $1) < 0.02 }
        }
        func underlined(_ rgb: [CGFloat]) -> Bool {
            near(field.attributedStringValue.attribute(.underlineColor, at: 0, effectiveRange: nil) as? NSColor, rgb)
        }
        func ringed(_ rgb: [CGFloat]) -> Bool {
            let ring = box.layer?.sublayers?.first { $0.name == "exact.authoredFocus" } as? CAShapeLayer
            return near(ring?.strokeColor.flatMap { NSColor(cgColor: $0) }, rgb)
        }
        box.focusVisible = true
        XCTAssertTrue(underlined([1, 0, 0]) && ringed([1, 0, 0]), "the accent above the box")
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["accent_color": blue]]]))
        XCTAssertTrue(underlined([0, 0, 1]) && ringed([0, 0, 1]), "an ancestor's new accent")
        var own = decorated
        own["accent_color"] = red
        p.apply(wireBatch([["op": "style", "id": 4, "style": own]]))
        XCTAssertTrue(underlined([1, 0, 0]) && ringed([1, 0, 0]), "the box's own accent")
        p.apply(wireBatch([["op": "style", "id": 4, "style": decorated]]))
        XCTAssertTrue(underlined([0, 0, 1]), "the ancestor's again")
        p.apply(wireBatch([["op": "children", "id": 2, "ids": []], ["op": "children", "id": 3, "ids": [4]]]))
        XCTAssertTrue(underlined([0, 1, 0]), "the accent of the box it moved under")
    }

    /// A native field's `:focus-visible color="unset"` is the colour around it (CSS `unset` on
    /// an inherited property), for its text and its own `currentcolor` line, a hover colour its
    /// parent takes later included; the look gone, its own colour is back.
    func testAFieldsUnsetLookColourIsItsParentsForItsTextAndLine() throws {
        session = ExactApp.shared.makeSession(label: "field-unset-ink-mac")
        let p = session.presenter
        let red: [Any] = [255.0, 0, 0, 255], green: [Any] = [0.0, 255, 0, 255], blue: [Any] = [0.0, 0, 255, 255]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view",
             "style": ["text_color": red, "written": ["text_color"], "looks": ["hover": ["text_color": green]]]],
            ["op": "create", "id": 2, "kind": "input", "props": ["value": "Docs"],
             "style": ["text_color": blue, "written": ["text_color"],
                       "looks": ["focus_visible": ["text_color": NSNull(), "text_decoration_line": "underline"]]]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 60],
            ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 240, "h": 40],
        ]))
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 60), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        let parent = try XCTUnwrap(p.views[1]), node = try XCTUnwrap(p.views[2]), field = try XCTUnwrap(node.field)
        XCTAssertTrue(node.isNativeTextControl)
        func near(_ color: NSColor?, _ rgb: [CGFloat]) -> Bool {
            guard let c = color?.usingColorSpace(.sRGB) else { return false }
            return zip([c.redComponent, c.greenComponent, c.blueComponent], rgb).allSatisfy { abs($0 - $1) < 0.02 }
        }
        func shows(_ rgb: [CGFloat]) -> Bool {
            near(field.textColor, rgb)
                && near(field.attributedStringValue.attribute(.underlineColor, at: 0, effectiveRange: nil) as? NSColor, rgb)
        }
        XCTAssertTrue(near(field.textColor, [0, 0, 1]), "its own colour")
        node.focusVisible = true
        XCTAssertTrue(shows([1, 0, 0]), "the parent's colour, text and line")
        p.setHoverPath([parent])
        XCTAssertTrue(shows([0, 1, 0]), "the parent's hover colour")
        p.setHoverPath([])
        XCTAssertTrue(shows([1, 0, 0]))
        node.focusVisible = false
        XCTAssertTrue(near(field.textColor, [0, 0, 1]), "its own colour again")
    }

    /// LLP 1114.007 D7 (#2787 item 3): `rangeFrame` on single-line plain text
    /// inputs (unfocused cell and focused field editor, scrolled, aligned,
    /// search/email, empty), refusing password/number/composing/hidden/out-of-range.
    func testSingleLineInputRangeFrameFocusedUnfocusedScrolledAndRefused() throws {
        session = ExactApp.shared.makeSession(label: "input-range-frame-mac")
        let p = session.presenter
        let value = "hello @alice world"
        let longValue = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "input", "props": ["id": "one", "value": value], "style": ["font_size": 16.0]],
            ["op": "create", "id": 3, "kind": "input", "props": ["id": "search", "type": "search", "value": value], "style": ["font_size": 16.0]],
            ["op": "create", "id": 4, "kind": "input", "props": ["id": "email", "type": "email", "value": "a@b.com"], "style": ["font_size": 16.0]],
            ["op": "create", "id": 5, "kind": "input", "props": ["id": "empty", "value": ""], "style": ["font_size": 16.0]],
            ["op": "create", "id": 6, "kind": "input", "props": ["id": "right", "value": "abc"], "style": ["font_size": 16.0, "text_align": "right"]],
            ["op": "create", "id": 7, "kind": "input", "props": ["id": "scrolled", "value": longValue], "style": ["font_size": 16.0]],
            ["op": "create", "id": 8, "kind": "input", "props": ["id": "pw", "type": "password", "value": "secret"], "style": ["font_size": 16.0]],
            ["op": "create", "id": 9, "kind": "input", "props": ["id": "num", "type": "number", "value": "12345"], "style": ["font_size": 16.0]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6, 7, 8, 9]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 420.0],
            ["op": "frame", "id": 2, "x": 20.0, "y": 10.0, "w": 240.0, "h": 34.0],
            ["op": "frame", "id": 3, "x": 20.0, "y": 54.0, "w": 240.0, "h": 34.0],
            ["op": "frame", "id": 4, "x": 20.0, "y": 98.0, "w": 240.0, "h": 34.0],
            ["op": "frame", "id": 5, "x": 20.0, "y": 142.0, "w": 240.0, "h": 34.0],
            ["op": "frame", "id": 6, "x": 20.0, "y": 186.0, "w": 240.0, "h": 34.0],
            ["op": "frame", "id": 7, "x": 20.0, "y": 230.0, "w": 110.0, "h": 34.0],
            ["op": "frame", "id": 8, "x": 20.0, "y": 274.0, "w": 240.0, "h": 34.0],
            ["op": "frame", "id": 9, "x": 20.0, "y": 318.0, "w": 240.0, "h": 34.0],
        ]))
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 420), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        p.viewport.layoutSubtreeIfNeeded()

        let node = try XCTUnwrap(p.views[2]), field = try XCTUnwrap(node.field)
        XCTAssertNil(field.currentEditor(), "unfocused before first responder")
        let u0 = try XCTUnwrap(p.rangeFrame(2, start: 0, end: 0))
        let u6 = try XCTUnwrap(p.rangeFrame(2, start: 6, end: 6))
        let uEnd = try XCTUnwrap(p.rangeFrame(2, start: UInt32(value.utf16.count), end: UInt32(value.utf16.count)))
        let uWord = try XCTUnwrap(p.rangeFrame(2, start: 6, end: 12))
        XCTAssertEqual(u0.width, 0)
        XCTAssertEqual(u6.width, 0)
        XCTAssertGreaterThan(u6.height, 10)
        XCTAssertGreaterThan(u6.minX, u0.minX + 20)
        XCTAssertGreaterThan(uEnd.minX, u6.minX + 40)
        XCTAssertEqual(uWord.minX, u6.minX, accuracy: 0.5)
        XCTAssertGreaterThan(uWord.width, 25)
        XCTAssertGreaterThanOrEqual(u6.minY, 10)
        XCTAssertLessThanOrEqual(u6.maxY, 44)

        // Focus: field editor answers and agrees with the unfocused cell layout.
        XCTAssertTrue(window.makeFirstResponder(field))
        let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
        let f0 = try XCTUnwrap(p.rangeFrame(2, start: 0, end: 0))
        let f6 = try XCTUnwrap(p.rangeFrame(2, start: 6, end: 6))
        let fEnd = try XCTUnwrap(p.rangeFrame(2, start: UInt32(value.utf16.count), end: UInt32(value.utf16.count)))
        let fWord = try XCTUnwrap(p.rangeFrame(2, start: 6, end: 12))
        XCTAssertEqual(f6.width, 0)
        XCTAssertEqual(f0.minX, u0.minX, accuracy: 2.5)
        XCTAssertEqual(f6.minX, u6.minX, accuracy: 2.5)
        XCTAssertEqual(fEnd.minX, uEnd.minX, accuracy: 2.5)
        XCTAssertEqual(f6.minY, u6.minY, accuracy: 2.5)
        XCTAssertEqual(fWord.minX, f6.minX, accuracy: 1.0)
        XCTAssertEqual(fWord.width, uWord.width, accuracy: 2.5)

        // Marked text returns nil until unmarked.
        editor.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertNil(p.rangeFrame(2, start: 0, end: 1))
        editor.unmarkText()
        XCTAssertNotNil(p.rangeFrame(2, start: 0, end: 1))

        // Search, email, empty, and right-aligned inputs answer inside their boxes.
        let searchCaret = try XCTUnwrap(p.rangeFrame(3, start: 6, end: 6))
        XCTAssertEqual(searchCaret.width, 0)
        XCTAssertGreaterThan(searchCaret.minX, 20)
        let emailCaret = try XCTUnwrap(p.rangeFrame(4, start: 2, end: 2))
        XCTAssertEqual(emailCaret.width, 0)
        let emptyCaret = try XCTUnwrap(p.rangeFrame(5, start: 0, end: 0))
        XCTAssertEqual(emptyCaret.width, 0)
        XCTAssertGreaterThan(emptyCaret.height, 10)
        let rightCaret = try XCTUnwrap(p.rangeFrame(6, start: 0, end: 0))
        XCTAssertGreaterThan(rightCaret.minX, 140, "right-aligned starts in the right half")

        // Scrolled focused input moves character rectangles with its scroll view.
        let scrollField = try XCTUnwrap(p.views[7]?.field)
        XCTAssertTrue(window.makeFirstResponder(scrollField))
        let scrollEditor = try XCTUnwrap(scrollField.currentEditor() as? NSTextView)
        let beforeScroll = try XCTUnwrap(p.rangeFrame(7, start: 0, end: 0))
        let endIdx = longValue.utf16.count
        scrollEditor.setSelectedRange(NSRange(location: endIdx, length: 0))
        scrollEditor.scrollRangeToVisible(NSRange(location: endIdx, length: 0))
        let afterScroll = try XCTUnwrap(p.rangeFrame(7, start: 0, end: 0))
        let scrolledEnd = try XCTUnwrap(p.rangeFrame(7, start: UInt32(endIdx), end: UInt32(endIdx)))
        XCTAssertLessThan(afterScroll.minX, beforeScroll.minX - 50, "offset 0 scrolled left")
        XCTAssertGreaterThanOrEqual(scrolledEnd.minX, 18)
        XCTAssertLessThanOrEqual(scrolledEnd.minX, 134)

        // Password, number, out-of-range, reversed, and hidden inputs return nil.
        XCTAssertNil(p.rangeFrame(8, start: 1, end: 1), "password refused")
        XCTAssertNil(p.rangeFrame(9, start: 1, end: 1), "number refused")
        XCTAssertNil(p.rangeFrame(2, start: 8, end: 6), "reversed refused")
        XCTAssertNil(p.rangeFrame(2, start: 0, end: 99), "past end refused")
        node.isHidden = true
        XCTAssertNil(p.rangeFrame(2, start: 0, end: 0), "hidden refused")
    }
}
#endif
