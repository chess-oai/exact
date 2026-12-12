#if os(iOS)
import UIKit
import XCTest
import ExactCore
@testable import ExactKit

/// LLP 1114.007 on UIKit: a textarea's decorations paint over its TextKit 2
/// layout, never in its storage; `rangeFrame` reads the field's own layout.
///   bun host/apple/build.mjs --test --ios
final class FieldDecorationsIOSTests: XCTestCase {
    private var window: UIWindow!

    // Style rows by kernel style id: text_color 75, text_decoration_line 71.
    private func presenter(_ value: String, spans: [(String, Int, Int)]) throws -> (Presenter, NodeView, TextArea) {
        let record = String(decoding: try JSONSerialization.data(withJSONObject: ["value": value, "spans": spans.map { ["name": $0.0, "start": $0.1, "end": $0.2] as [String: Any] }]), as: UTF8.self)
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "textarea", "props": ["id": "composer", "value": value, "decorations": record, "decorationStyles": ##"{"mention":[[75,"#0000ff"],[71,"underline"]]}"##], "handlers": ["input"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 120.0],
        ]))
        let node = try XCTUnwrap(p.views[2]), field = try XCTUnwrap(node.textArea as? TextArea)
        node.restyleDecorations()
        return (p, node, field)
    }

    func testScrollMetricsFollowTheTextareaBeforeItScrolls() throws {
        let value = Array(repeating: "many lines to scroll", count: 70).joined(separator: "\n")
        let (p, node, _) = try presenter(value, spans: [])
        let narrow = try XCTUnwrap(p.textareaScrollMetrics(2))
        XCTAssertGreaterThan(narrow[3], narrow[5])
        XCTAssertEqual(narrow[0], 0)
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 0, "y": 0, "w": 350, "h": 140]]))
        let wide = try XCTUnwrap(p.textareaScrollMetrics(2))
        XCTAssertGreaterThan(wide[4], narrow[4])
        XCTAssertGreaterThan(wide[5], narrow[5])
        node.isHidden = true
        XCTAssertNil(p.textareaScrollMetrics(2))
    }

    func testSpansAreRenderingAttributesAndTheStorageIsUntouched() throws {
        let value = "hi @alice end"
        let (p, node, field) = try presenter(value, spans: [("mention", 3, 9)])
        let manager = try XCTUnwrap(field.textLayoutManager), content = try XCTUnwrap(manager.textContentManager)
        let at = try XCTUnwrap(content.location(content.documentRange.location, offsetBy: 4))
        var painted: [NSAttributedString.Key: Any] = [:]
        manager.enumerateRenderingAttributes(from: content.documentRange.location, reverse: false) { _, attributes, range in
            if range.contains(at) { painted = attributes; return false }
            return true
        }
        XCTAssertNotNil(painted[.foregroundColor])
        XCTAssertEqual(field.decorations?.drawsLines, true)
        XCTAssertNil(field.textStorage.attribute(.underlineStyle, at: 4, effectiveRange: nil))
        XCTAssertEqual(field.text, value)
        XCTAssertFalse(field.undoManager?.canUndo ?? false)
        _ = field.becomeFirstResponder()
        field.selectedRange = NSRange(location: 0, length: 0)
        field.insertText("!")
        node.restyleDecorations()
        XCTAssertEqual(field.decorations?.state["provisional"] as? Bool, true)
        field.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0))
        XCTAssertNil(p.rangeFrame(2, start: 0, end: 1), "no range is read while text is marked")
        field.unmarkText()
    }

    /// A range's box is its text's (the font's content area at the
    /// baseline TextKit lays the line on), not the line's, which a tall
    /// line height grows: the grammar's, as Chrome and Linux answer
    /// (theme2's 22:27 ruling). The baseline is read here from the layout
    /// fragment's line, apart from the reader's segment, on a hard line and
    /// on a soft-wrapped one; an empty last line's caret is its own line's.
    func testRangeFrameIsTheTextsBoxUnderATallLine() throws {
        let value = "abc def\nghi and a line long enough to wrap in the field at least once\n"
        let (p, _, field) = try presenter(value, spans: [])
        // The field's font as a styled one has it (this fixture sets none).
        field.font = UIFont.systemFont(ofSize: 16)
        let storage = field.textStorage
        let face = try XCTUnwrap(storage.attribute(.font, at: 0, effectiveRange: nil) as? UIFont ?? field.font)
        let (ascent, descent) = CSSLineBox.content(face as CTFont)
        let manager = try XCTUnwrap(field.textLayoutManager), content = try XCTUnwrap(manager.textContentManager)
        // The viewport top of the text box on the line holding `offset`.
        func expected(_ offset: Int) throws -> CGFloat {
            let at = try XCTUnwrap(content.location(content.documentRange.location, offsetBy: offset))
            manager.ensureLayout(for: content.documentRange)
            let fragment = try XCTUnwrap(manager.textLayoutFragment(for: at))
            let local = content.offset(from: try XCTUnwrap(fragment.rangeInElement.location as NSTextLocation?), to: at)
            let line = try XCTUnwrap(fragment.textLineFragments.first { NSLocationInRange(local, $0.characterRange) || local == NSMaxRange($0.characterRange) } ?? fragment.textLineFragments.last)
            let baseline = fragment.layoutFragmentFrame.minY + line.typographicBounds.minY + line.glyphOrigin.y
            let origin = CGPoint(x: field.textContainerInset.left, y: field.textContainerInset.top)
            return InspectionGeometry.box(CGRect(x: 0, y: baseline - ascent + origin.y, width: 1, height: 1), of: field, viewport: p.viewport).minY
        }
        for tall in [false, true] {
            if tall {
                let style = NSMutableParagraphStyle(); style.minimumLineHeight = 40; style.maximumLineHeight = 40
                storage.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: value.utf16.count))
                field.layoutIfNeeded()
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

    func testRangeFrameIsTheCaretWhenCollapsedAndTheUnionOtherwise() throws {
        let value = "hi @alice and more text that wraps onto the next line of the field"
        let (p, _, _) = try presenter(value, spans: [])
        let caret = try XCTUnwrap(p.rangeFrame(2, start: 3, end: 3))
        XCTAssertEqual(caret.width, 0)
        XCTAssertGreaterThan(caret.height, 8)
        let word = try XCTUnwrap(p.rangeFrame(2, start: 3, end: 9))
        XCTAssertGreaterThan(word.width, 20)
        let all = try XCTUnwrap(p.rangeFrame(2, start: 0, end: UInt32(value.utf16.count)))
        XCTAssertGreaterThan(all.height, word.height * 1.5)
        XCTAssertNil(p.rangeFrame(2, start: 0, end: UInt32(value.utf16.count + 1)))
    }

    /// A new width rewraps the text, and the lines its decorations draw are
    /// drawn again with it, not stretched from the old picture.
    func testANewWidthDrawsTheLinesAgain() throws {
        let value = "word word word word word word @alice end"
        let (p, _, field) = try presenter(value, spans: [("mention", 30, 36)])
        XCTAssertEqual(field.decorations?.drawsLines, true)
        field.layoutIfNeeded()
        field.layer.displayIfNeeded()
        XCTAssertFalse(field.layer.needsDisplay())
        let before = try XCTUnwrap(p.rangeFrame(2, start: 30, end: 36))
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 0, "y": 0, "w": 150, "h": 120]]))
        field.layoutIfNeeded()
        XCTAssertTrue(field.layer.needsDisplay(), "the lines are drawn again at the new width")
        let after = try XCTUnwrap(p.rangeFrame(2, start: 30, end: 36))
        XCTAssertGreaterThan(after.minY, before.minY + 1, "the decorated run moved to a later line")
    }

    /// LLP 1114.007 D7 (#2787 item 3): `rangeFrame` on single-line plain text
    /// UIKit `UITextField` (unfocused, focused, scrolled, aligned, search/email,
    /// empty), refusing password/number/marked/hidden/out-of-range.
    func testSingleLineInputRangeFrameFocusedUnfocusedScrolledAndRefused() throws {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 500))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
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
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 500.0],
            ["op": "frame", "id": 2, "x": 20.0, "y": 10.0, "w": 240.0, "h": 38.0],
            ["op": "frame", "id": 3, "x": 20.0, "y": 58.0, "w": 240.0, "h": 38.0],
            ["op": "frame", "id": 4, "x": 20.0, "y": 106.0, "w": 240.0, "h": 38.0],
            ["op": "frame", "id": 5, "x": 20.0, "y": 154.0, "w": 240.0, "h": 38.0],
            ["op": "frame", "id": 6, "x": 20.0, "y": 202.0, "w": 240.0, "h": 38.0],
            ["op": "frame", "id": 7, "x": 20.0, "y": 250.0, "w": 110.0, "h": 38.0],
            ["op": "frame", "id": 8, "x": 20.0, "y": 298.0, "w": 240.0, "h": 38.0],
            ["op": "frame", "id": 9, "x": 20.0, "y": 346.0, "w": 240.0, "h": 38.0],
        ]))
        p.viewport.layoutIfNeeded()

        let node = try XCTUnwrap(p.views[2]), field = try XCTUnwrap(node.field)
        XCTAssertFalse(field.isEditing)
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
        XCTAssertLessThanOrEqual(u6.maxY, 48)

        // Focus: UIKit's live UITextInput geometry matches unfocused layout.
        XCTAssertTrue(field.becomeFirstResponder())
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        field.layoutIfNeeded()
        XCTAssertTrue(field.isEditing)
        let f0 = try XCTUnwrap(p.rangeFrame(2, start: 0, end: 0))
        let f6 = try XCTUnwrap(p.rangeFrame(2, start: 6, end: 6))
        let fEnd = try XCTUnwrap(p.rangeFrame(2, start: UInt32(value.utf16.count), end: UInt32(value.utf16.count)))
        let fWord = try XCTUnwrap(p.rangeFrame(2, start: 6, end: 12))
        XCTAssertEqual(f6.width, 0)
        XCTAssertEqual(f0.minX, u0.minX, accuracy: 3.0)
        XCTAssertEqual(f6.minX, u6.minX, accuracy: 3.0)
        XCTAssertEqual(fEnd.minX, uEnd.minX, accuracy: 3.0)
        XCTAssertEqual(f6.minY, u6.minY, accuracy: 3.0)
        XCTAssertEqual(fWord.minX, f6.minX, accuracy: 2.0)
        XCTAssertEqual(fWord.width, uWord.width, accuracy: 3.0)

        // Marked text returns nil until unmarked.
        field.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0))
        XCTAssertNil(p.rangeFrame(2, start: 0, end: 1))
        field.unmarkText()
        XCTAssertNotNil(p.rangeFrame(2, start: 0, end: 1))

        // Search, email, empty, and right-aligned inputs.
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

        // Scrolled focused UITextField moves offset 0 left when scrolled horizontally.
        let scrollField = try XCTUnwrap(p.views[7]?.field)
        XCTAssertTrue(scrollField.becomeFirstResponder())
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        scrollField.layoutIfNeeded()
        let beforeScroll0 = try XCTUnwrap(p.rangeFrame(7, start: 0, end: 0))
        // Find the public UIScrollView ancestor inside UITextField (its horizontal editor scrollport)
        // and also verify typing + layout tracks its contentOffset cleanly.
        var sv: UIScrollView?
        var cur: UIView? = scrollField.textInputView
        while let v = cur, v !== scrollField {
            if let s = v as? UIScrollView { sv = s; break }
            cur = v.superview
        }
        if let sv {
            let maxOffset = max(0, sv.contentSize.width - sv.bounds.width)
            XCTAssertGreaterThan(maxOffset, 100, "narrow field editor overflows horizontally")
            sv.setContentOffset(CGPoint(x: maxOffset, y: 0), animated: false)
            scrollField.layoutIfNeeded()
        } else {
            scrollField.insertText("!")
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1))
            scrollField.layoutIfNeeded()
        }
        let endAfter = (scrollField.text ?? "").utf16.count
        let scrolled0 = try XCTUnwrap(p.rangeFrame(7, start: 0, end: 0))
        let scrolledEnd = try XCTUnwrap(p.rangeFrame(7, start: UInt32(endAfter), end: UInt32(endAfter)))
        XCTAssertLessThan(scrolled0.minX, beforeScroll0.minX - 100, "offset 0 scrolled left: \(scrolled0) vs \(beforeScroll0) sv=\(String(describing: sv?.contentOffset))")
        XCTAssertGreaterThanOrEqual(scrolledEnd.minX, 15)
        XCTAssertLessThanOrEqual(scrolledEnd.minX, 138)

        // Password, number, out-of-range, reversed, and hidden inputs return nil.
        XCTAssertNil(p.rangeFrame(8, start: 1, end: 1), "password refused")
        XCTAssertNil(p.rangeFrame(9, start: 1, end: 1), "number refused")
        XCTAssertNil(p.rangeFrame(2, start: 8, end: 6), "reversed refused")
        XCTAssertNil(p.rangeFrame(2, start: 0, end: 99), "past end refused")
        node.isHidden = true
        XCTAssertNil(p.rangeFrame(2, start: 0, end: 0), "hidden refused")
    }

    /// LLP 1114.007 D7 (#2787 item 3): single-line `UITextField` `rangeFrame`
    /// agrees between unfocused, focused, and rendered glyph pixels across
    /// custom padding, RTL, right/center alignment, empty focused, and scrolled
    /// horizontal overflow.
    func testSingleLineInputRangeFrameRtlPaddingEmptyAndRenderedPixels() throws {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 500))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        let black: [Double] = [0, 0, 0, 255]
        let white: [Double] = [255, 255, 255, 255]
        let rtlVal = "שלום עולם"
        let longVal = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["background_color": white]],
            // 2: custom padding + appearance:none (plain box, exact padding_left=24, padding_right=12 via kernelContentBox)
            ["op": "create", "id": 2, "kind": "input", "props": ["id": "padded", "value": "hello world"],
             "style": ["font_size": 16.0, "color": black, "background_color": white, "appearance": "none"]],
            // 3: RTL Hebrew
            ["op": "create", "id": 3, "kind": "input", "props": ["id": "rtl", "value": rtlVal],
             "style": ["font_size": 16.0, "color": black, "background_color": white, "appearance": "none", "direction": "rtl"]],
            // 4: right-aligned
            ["op": "create", "id": 4, "kind": "input", "props": ["id": "right", "value": "right text"],
             "style": ["font_size": 16.0, "color": black, "background_color": white, "appearance": "none", "text_align": "right"]],
            // 5: center-aligned
            ["op": "create", "id": 5, "kind": "input", "props": ["id": "center", "value": "center"],
             "style": ["font_size": 16.0, "color": black, "background_color": white, "appearance": "none", "text_align": "center"]],
            // 6: empty LTR padded
            ["op": "create", "id": 6, "kind": "input", "props": ["id": "empty", "value": ""],
             "style": ["font_size": 16.0, "color": black, "background_color": white, "appearance": "none"]],
            // 7: empty RTL
            ["op": "create", "id": 7, "kind": "input", "props": ["id": "empty-rtl", "value": ""],
             "style": ["font_size": 16.0, "color": black, "background_color": white, "appearance": "none", "direction": "rtl"]],
            // 8: narrow scrolled
            ["op": "create", "id": 8, "kind": "input", "props": ["id": "scrolled", "value": longVal],
             "style": ["font_size": 16.0, "color": black, "background_color": white, "appearance": "none"]],
            // 9: native roundedRect field with kernelContentBox padding (left=24, right=12)
            ["op": "create", "id": 9, "kind": "input", "props": ["id": "native-padded", "value": "hello world"],
             "style": ["font_size": 16.0, "color": black, "background_color": white]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6, 7, 8, 9]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 500.0],
            ["op": "frame", "id": 2, "x": 20.0, "y": 10.0, "w": 240.0, "h": 38.0],
            ["op": "frame", "id": 3, "x": 20.0, "y": 58.0, "w": 240.0, "h": 38.0],
            ["op": "frame", "id": 4, "x": 20.0, "y": 106.0, "w": 240.0, "h": 38.0],
            ["op": "frame", "id": 5, "x": 20.0, "y": 154.0, "w": 240.0, "h": 38.0],
            ["op": "frame", "id": 6, "x": 20.0, "y": 202.0, "w": 240.0, "h": 38.0],
            ["op": "frame", "id": 7, "x": 20.0, "y": 250.0, "w": 240.0, "h": 38.0],
            ["op": "frame", "id": 8, "x": 20.0, "y": 298.0, "w": 120.0, "h": 38.0],
            ["op": "frame", "id": 9, "x": 20.0, "y": 346.0, "w": 240.0, "h": 38.0],
        ]))
        p.views[2]?.applyKernelContentBox(CGRect(x: 24, y: 0, width: 204, height: 38), padding: [0, 12, 0, 24])
        p.views[3]?.applyKernelContentBox(CGRect(x: 8, y: 0, width: 224, height: 38), padding: [0, 8, 0, 8])
        p.views[4]?.applyKernelContentBox(CGRect(x: 8, y: 0, width: 224, height: 38), padding: [0, 8, 0, 8])
        p.views[6]?.applyKernelContentBox(CGRect(x: 18, y: 0, width: 222, height: 38), padding: [0, 0, 0, 18])
        p.views[7]?.applyKernelContentBox(CGRect(x: 0, y: 0, width: 226, height: 38), padding: [0, 14, 0, 0])
        p.views[8]?.applyKernelContentBox(CGRect(x: 8, y: 0, width: 104, height: 38), padding: [0, 8, 0, 8])
        p.views[9]?.applyKernelContentBox(CGRect(x: 24, y: 0, width: 204, height: 38), padding: [0, 12, 0, 24])
        p.viewport.layoutIfNeeded()

        func renderInkBox(in rect: CGRect) throws -> CGRect {
            window.layoutIfNeeded()
            let format = UIGraphicsImageRendererFormat()
            format.scale = 1
            let image = UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { ctx in
                window.layer.render(in: ctx.cgContext)
            }
            let cg = try XCTUnwrap(image.cgImage)
            let w = cg.width, h = cg.height
            var rgba = [UInt8](repeating: 255, count: w * h * 4)
            let cs = CGColorSpaceCreateDeviceRGB()
            let ctx = try XCTUnwrap(CGContext(data: &rgba, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                              space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
            var minX = w, minY = h, maxX = -1, maxY = -1
            let x0 = max(0, Int(rect.minX)), x1 = min(w, Int(rect.maxX))
            let y0 = max(0, Int(rect.minY)), y1 = min(h, Int(rect.maxY))
            for y in y0..<y1 {
                for x in x0..<x1 {
                    let i = (y * w + x) * 4
                    let r = Int(rgba[i]), g = Int(rgba[i + 1]), b = Int(rgba[i + 2])
                    if r < 150 && g < 150 && b < 150 && abs(r - g) < 25 && abs(g - b) < 25 {
                        if x < minX { minX = x }; if x > maxX { maxX = x }
                        if y < minY { minY = y }; if y > maxY { maxY = y }
                    }
                }
            }
            XCTAssertGreaterThanOrEqual(maxX, 0, "expected rendered glyph ink in \(rect)")
            return CGRect(x: minX, y: minY, width: maxX - minX + 1, height: maxY - minY + 1)
        }

        // 1. Padded field (unfocused vs focused vs rendered ink) — both appearance:none and native roundedRect
        let padInk = try renderInkBox(in: CGRect(x: 20, y: 10, width: 240, height: 38))
        let padU0 = try XCTUnwrap(p.rangeFrame(2, start: 0, end: 0))
        let padUEnd = try XCTUnwrap(p.rangeFrame(2, start: 11, end: 11))
        XCTAssertEqual(padU0.minX, 44.0, accuracy: 1.5, "padding_left=24 shifts start to 20+24=44: \(padU0)")
        XCTAssertEqual(padU0.minX, padInk.minX, accuracy: 3.0, "padded u0=\(padU0) vs ink=\(padInk)")
        XCTAssertEqual(padUEnd.minX, padInk.maxX, accuracy: 3.0, "padded uEnd=\(padUEnd) vs ink=\(padInk)")
        XCTAssertLessThanOrEqual(padU0.minY, padInk.minY + 1.0)
        XCTAssertGreaterThanOrEqual(padU0.maxY, padInk.maxY - 1.0)
        let padField = try XCTUnwrap(p.views[2]?.field)
        XCTAssertTrue(padField.becomeFirstResponder())
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        padField.layoutIfNeeded()
        let padF0 = try XCTUnwrap(p.rangeFrame(2, start: 0, end: 0))
        let padFEnd = try XCTUnwrap(p.rangeFrame(2, start: 11, end: 11))
        XCTAssertEqual(padF0.minX, padU0.minX, accuracy: 3.0, "padded focused vs unfocused start")
        XCTAssertEqual(padFEnd.minX, padUEnd.minX, accuracy: 3.0, "padded focused vs unfocused end")
        padField.resignFirstResponder()

        let natInk = try renderInkBox(in: CGRect(x: 24, y: 350, width: 232, height: 30))
        let natU0 = try XCTUnwrap(p.rangeFrame(9, start: 0, end: 0))
        let natUEnd = try XCTUnwrap(p.rangeFrame(9, start: 11, end: 11))
        XCTAssertEqual(natU0.minX, 44.0, accuracy: 1.5, "native padded start=44: \(natU0)")
        XCTAssertEqual(natU0.minX, natInk.minX, accuracy: 3.0, "native padded u0=\(natU0) vs ink=\(natInk)")
        XCTAssertEqual(natUEnd.minX, natInk.maxX, accuracy: 3.0, "native padded uEnd=\(natUEnd) vs ink=\(natInk)")
        let natField = try XCTUnwrap(p.views[9]?.field)
        XCTAssertTrue(natField.becomeFirstResponder())
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        natField.layoutIfNeeded()
        let natF0 = try XCTUnwrap(p.rangeFrame(9, start: 0, end: 0))
        XCTAssertEqual(natF0.minX, natU0.minX, accuracy: 3.0, "native padded focused=\(natF0) vs unfocused=\(natU0)")
        natField.resignFirstResponder()

        // 2. RTL Hebrew (unfocused vs focused vs rendered ink)
        let rtlInk = try renderInkBox(in: CGRect(x: 20, y: 58, width: 240, height: 38))
        let rtlU0 = try XCTUnwrap(p.rangeFrame(3, start: 0, end: 0))
        let rtlU5 = try XCTUnwrap(p.rangeFrame(3, start: 5, end: 5))
        let rtlUEnd = try XCTUnwrap(p.rangeFrame(3, start: UInt32(rtlVal.utf16.count), end: UInt32(rtlVal.utf16.count)))
        XCTAssertGreaterThan(rtlU0.minX, rtlU5.minX, "RTL offset 0 right of offset 5: \(rtlU0) vs \(rtlU5)")
        XCTAssertGreaterThan(rtlU5.minX, rtlUEnd.minX, "RTL offset 5 right of end: \(rtlU5) vs \(rtlUEnd)")
        XCTAssertEqual(rtlU0.minX, rtlInk.maxX, accuracy: 3.5, "RTL u0=\(rtlU0) vs ink=\(rtlInk)")
        XCTAssertEqual(rtlUEnd.minX, rtlInk.minX, accuracy: 3.5, "RTL uEnd=\(rtlUEnd) vs ink=\(rtlInk)")
        let rtlField = try XCTUnwrap(p.views[3]?.field)
        XCTAssertTrue(rtlField.becomeFirstResponder())
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        rtlField.layoutIfNeeded()
        let rtlF0 = try XCTUnwrap(p.rangeFrame(3, start: 0, end: 0))
        let rtlF5 = try XCTUnwrap(p.rangeFrame(3, start: 5, end: 5))
        let rtlFEnd = try XCTUnwrap(p.rangeFrame(3, start: UInt32(rtlVal.utf16.count), end: UInt32(rtlVal.utf16.count)))
        XCTAssertEqual(rtlF0.minX, rtlU0.minX, accuracy: 3.5, "RTL focused vs unfocused start: \(rtlF0) vs \(rtlU0)")
        XCTAssertEqual(rtlF5.minX, rtlU5.minX, accuracy: 3.5, "RTL focused vs unfocused mid: \(rtlF5) vs \(rtlU5)")
        XCTAssertEqual(rtlFEnd.minX, rtlUEnd.minX, accuracy: 3.5, "RTL focused vs unfocused end: \(rtlFEnd) vs \(rtlUEnd)")
        rtlField.resignFirstResponder()

        // 3. Right-aligned and center-aligned (unfocused vs focused vs rendered ink)
        let rightInk = try renderInkBox(in: CGRect(x: 20, y: 106, width: 240, height: 38))
        let rightU0 = try XCTUnwrap(p.rangeFrame(4, start: 0, end: 0))
        let rightUEnd = try XCTUnwrap(p.rangeFrame(4, start: 10, end: 10))
        XCTAssertEqual(rightU0.minX, rightInk.minX, accuracy: 3.0, "right u0=\(rightU0) vs ink=\(rightInk)")
        XCTAssertEqual(rightUEnd.minX, rightInk.maxX, accuracy: 3.0, "right uEnd=\(rightUEnd) vs ink=\(rightInk)")
        let rightField = try XCTUnwrap(p.views[4]?.field)
        XCTAssertTrue(rightField.becomeFirstResponder())
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        rightField.layoutIfNeeded()
        let rightF0 = try XCTUnwrap(p.rangeFrame(4, start: 0, end: 0))
        let rightFEnd = try XCTUnwrap(p.rangeFrame(4, start: 10, end: 10))
        XCTAssertEqual(rightF0.minX, rightU0.minX, accuracy: 3.0, "right focused vs unfocused start: \(rightF0) vs \(rightU0)")
        XCTAssertEqual(rightFEnd.minX, rightUEnd.minX, accuracy: 3.0, "right focused vs unfocused end: \(rightFEnd) vs \(rightUEnd)")
        rightField.resignFirstResponder()

        let centerInk = try renderInkBox(in: CGRect(x: 20, y: 154, width: 240, height: 38))
        let centerU0 = try XCTUnwrap(p.rangeFrame(5, start: 0, end: 0))
        let centerUEnd = try XCTUnwrap(p.rangeFrame(5, start: 6, end: 6))
        XCTAssertEqual(centerU0.minX, centerInk.minX, accuracy: 3.0, "center u0=\(centerU0) vs ink=\(centerInk)")
        XCTAssertEqual(centerUEnd.minX, centerInk.maxX, accuracy: 3.0, "center uEnd=\(centerUEnd) vs ink=\(centerInk)")

        // 4. Empty LTR and empty RTL — both unfocused and focused
        let emptyU0 = try XCTUnwrap(p.rangeFrame(6, start: 0, end: 0))
        let emptyField = try XCTUnwrap(p.views[6]?.field)
        XCTAssertTrue(emptyField.becomeFirstResponder())
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        emptyField.layoutIfNeeded()
        let emptyF0 = try XCTUnwrap(p.rangeFrame(6, start: 0, end: 0))
        XCTAssertEqual(emptyF0.minX, emptyU0.minX, accuracy: 3.0, "empty LTR focused=\(emptyF0) vs unfocused=\(emptyU0)")
        XCTAssertEqual(emptyF0.minY, emptyU0.minY, accuracy: 3.0, "empty LTR y focused=\(emptyF0) vs unfocused=\(emptyU0)")
        emptyField.resignFirstResponder()

        let emptyRtlU0 = try XCTUnwrap(p.rangeFrame(7, start: 0, end: 0))
        let emptyRtlField = try XCTUnwrap(p.views[7]?.field)
        XCTAssertTrue(emptyRtlField.becomeFirstResponder())
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        emptyRtlField.layoutIfNeeded()
        let emptyRtlF0 = try XCTUnwrap(p.rangeFrame(7, start: 0, end: 0))
        XCTAssertEqual(emptyRtlF0.minX, emptyRtlU0.minX, accuracy: 3.5, "empty RTL focused=\(emptyRtlF0) vs unfocused=\(emptyRtlU0)")
        emptyRtlField.resignFirstResponder()

        // 5. Scrolled narrow field — scroll to end and compare rangeFrame(end) against rendered rightmost ink
        let scrollField = try XCTUnwrap(p.views[8]?.field)
        XCTAssertTrue(scrollField.becomeFirstResponder())
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        scrollField.layoutIfNeeded()
        var sv: UIScrollView?
        var cur: UIView? = scrollField.textInputView
        while let v = cur, v !== scrollField {
            if let s = v as? UIScrollView { sv = s; break }
            cur = v.superview
        }
        if let sv {
            let maxOffset = max(0, sv.contentSize.width - sv.bounds.width)
            sv.setContentOffset(CGPoint(x: maxOffset, y: 0), animated: false)
            scrollField.layoutIfNeeded()
        }
        let scrolledInk = try renderInkBox(in: CGRect(x: 20, y: 298, width: 120, height: 38))
        let endIdx = UInt32(longVal.utf16.count)
        let scrolledEnd = try XCTUnwrap(p.rangeFrame(8, start: endIdx, end: endIdx))
        XCTAssertEqual(scrolledEnd.minX, scrolledInk.maxX, accuracy: 4.0, "scrolled end=\(scrolledEnd) vs ink=\(scrolledInk)")
    }
}
#endif
