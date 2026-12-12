// LLP 1045.000 (#2789): inline atoms on plain `text` and `textarea` without
// `markup="markdown"` (omitted `markup` or `markup="none"`). Declared atom
// forms draw as pills while all other text remains literal, Return inserts
// only a newline, Markdown formatting commands are unavailable, and plain-field
// behaviors (composition events, native chrome, copy plain text, and source
// UTF-16 selection offsets across pills) hold on macOS and iOS.
import XCTest
import CoreText
@testable import ExactKit
@testable import ExactMarkdown
#if os(iOS)
@testable import ExactTextSelection
#endif

private let plainKinds = #"[{"name":"mention","prefix":"@"},{"name":"citation","link":"t3-citation:"}]"#
private let plainFaces = #"[{"source":"@ada","label":"Ada","icon":"","title":"Mention","ariaLabel":"Ada Lovelace"},{"source":"[Quote](t3-citation:1)","label":"A quote","icon":"","title":"Quoted passage"}]"#
private let plainSource = "🐈 *word* @ada [Quote](t3-citation:1) [site](/elsewhere) `code`\n# heading\n- item"

private func utf16Range(_ needle: String, in haystack: String = plainSource) -> NSRange {
    (haystack as NSString).range(of: needle)
}

final class PlainAtomReaderTests: XCTestCase {
    private var session: ExactSession?
    #if os(macOS)
    private var window: NSWindow?
    #else
    private var window: UIWindow?
    #endif

    override func setUp() { super.setUp(); ExactMarkdown.install() }
    override func tearDown() {
        #if os(macOS)
        window?.close()
        #endif
        session?.destroy(); session = nil; window = nil; super.tearDown()
    }

    private func makeReader(
        text: String = plainSource,
        markup: String? = nil,
        faces: String = plainFaces,
        style: [String: Any] = [:]
    ) -> (Presenter, NodeView) {
        let made = ExactApp.shared.makeSession(label: "plain-atom-reader")
        session = made
        let p = made.presenter
        var props: [String: String] = ["id": "reader", "text": text, "atoms": plainKinds, "atomFaces": faces]
        if let markup { props["markup"] = markup }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": props, "style": style, "handlers": ["atompress", "selectionchange"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 600.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 520.0, "h": 140.0],
        ]))
        #if os(macOS)
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        w.isReleasedWhenClosed = false
        w.contentView = p.viewport
        #else
        let w = UIWindow(frame: CGRect(x: 0, y: 0, width: 600, height: 300))
        p.viewport.frame = w.bounds
        w.addSubview(p.viewport)
        w.makeKeyAndVisible()
        #endif
        window = w
        return (p, p.views[2]!)
    }

    func testPlainReaderExpandsOnlyDeclaredAtomsAndKeepsMarkdownLiteral() throws {
        for markup in [nil as String?, "none"] {
            let (p, node) = makeReader(markup: markup, style: ["white_space": "pre-wrap"])
            XCTAssertFalse(node.isMarkdown)
            XCTAssertTrue(node.hasPlainAtoms)
            XCTAssertTrue(node.usesAtomMarkup)
            let runs = node.paragraphSpec().runs
            let atomRuns = runs.filter { $0.href.hasPrefix(MarkupRuns.atomScheme) }
            XCTAssertEqual(atomRuns.count, 2, "only @ada and [Quote](t3-citation:1) become pills")
            // Markdown constructs stay completely literal and unstyled.
            for run in runs {
                XCTAssertFalse(run.italic)
                XCTAssertNotEqual(run.family, MarkupRuns.monospaceFamily)
                XCTAssertEqual(run.size, PageFacts.defaultRootFontSize, accuracy: 0.1)
                if !run.href.hasPrefix(MarkupRuns.atomScheme) { XCTAssertTrue(run.href.isEmpty) }
            }
            let joined = runs.map(\.text).joined()
            XCTAssertTrue(joined.contains("*word*"), joined)
            XCTAssertTrue(joined.contains("[site](/elsewhere)"), joined)
            XCTAssertTrue(joined.contains("`code`"), joined)
            XCTAssertTrue(joined.contains("# heading"), joined)
            XCTAssertTrue(joined.contains("- item"), joined)
            XCTAssertEqual(node.spokenContent, "🐈 *word* Ada Lovelace A quote [site](/elsewhere) `code`\n# heading\n- item")
            XCTAssertTrue(node.hasReaderAtoms)
            let a11yRuns = node.readerAtomRuns()
            XCTAssertEqual(a11yRuns.map(\.label), ["Ada Lovelace", "A quote"])
            let mention = utf16Range("@ada")
            let pill = try XCTUnwrap(p.rangeFrame(2, start: UInt32(mention.location), end: UInt32(NSMaxRange(mention))))
            XCTAssertGreaterThan(pill.width, 10)
            XCTAssertGreaterThan(pill.height, 10)
            let startEdge = try XCTUnwrap(p.rangeFrame(2, start: UInt32(mention.location), end: UInt32(mention.location)))
            let endEdge = try XCTUnwrap(p.rangeFrame(2, start: UInt32(NSMaxRange(mention)), end: UInt32(NSMaxRange(mention))))
            XCTAssertEqual(startEdge.minX, pill.minX, accuracy: 0.5)
            XCTAssertEqual(endEdge.minX, pill.maxX, accuracy: 0.5)
            XCTAssertNil(p.rangeFrame(2, start: 0, end: 2))
            tearDown()
            setUp()
        }
    }

    func testPlainReaderDynamicFacesUpdatePills() {
        let (p, node) = makeReader(text: "Hi @ada now")
        XCTAssertEqual(node.spokenContent, "Hi Ada Lovelace now")
        p.apply(wireBatch([["op": "props", "id": 2, "set": [
            "atomFaces": #"[{"source":"@ada","label":"Ada L.","icon":"","title":"","ariaLabel":"Ada L."}]"#
        ]]]))
        XCTAssertEqual(node.spokenContent, "Hi Ada L. now")
        XCTAssertTrue(node.paragraphSpec().runs.map(\.text).joined().contains("Ada\u{00A0}L."))
    }

    func testPlainReaderSelectionOffsetsCountSourceUnitsAcrossPillsAndCollapse() {
        let (_, sample) = makeReader(text: "@ada example")
        let sLo = sample.shapedOffset(5, end: false)
        let sHi = sample.shapedOffset(12, end: true)
        XCTAssertEqual(sample.sourceOffset(sLo, end: false), 5)
        XCTAssertEqual(sample.sourceOffset(sHi, end: true), 12)
        // Selecting strictly inside the pill snaps to its start (end: false) or end (end: true).
        XCTAssertEqual(sample.sourceOffset(2, end: false), 0)
        XCTAssertEqual(sample.sourceOffset(2, end: true), 4)
        XCTAssertEqual(sample.shapedOffset(2, end: false), 0)
        XCTAssertEqual(sample.shapedOffset(2, end: true), sample.shapedOffset(4, end: true))

        // With CSS whitespace collapsing around a pill, source offsets still align to raw source.
        tearDown(); setUp()
        let spaced = "  Ask  [Quote](t3-citation:1)  now!  "
        let (_, collapsed) = makeReader(text: spaced)
        let nowStart = (spaced as NSString).range(of: "now").location
        let nowEnd = nowStart + 3
        let shapedNowStart = collapsed.shapedOffset(nowStart, end: false)
        let shapedNowEnd = collapsed.shapedOffset(nowEnd, end: true)
        XCTAssertEqual(collapsed.sourceOffset(shapedNowStart, end: false), nowStart)
        XCTAssertEqual(collapsed.sourceOffset(shapedNowEnd, end: true), nowEnd)
        let joined = collapsed.paragraphSpec().runs.map(\.text).joined()
        XCTAssertEqual((joined as NSString).substring(with: NSRange(location: shapedNowStart, length: shapedNowEnd - shapedNowStart)), "now")
        XCTAssertFalse(joined.hasPrefix("  "), "surrounding spaces collapse under white-space: normal")
        XCTAssertFalse(joined.hasSuffix("  "), "trailing spaces collapse under white-space: normal")
    }
}

#if os(macOS)
import AppKit

@MainActor
final class PlainAtomEditorMacTests: XCTestCase {
    private var session: ExactSession?
    private var window: NSWindow?

    override func setUp() { super.setUp(); ExactMarkdown.install() }
    override func tearDown() {
        window?.makeFirstResponder(nil)
        window?.close()
        window = nil
        session?.destroy()
        session = nil
        super.tearDown()
    }

    private func makeEditor(
        text: String = plainSource,
        markup: String? = nil,
        faces: String = plainFaces,
        handlers: [String] = ["input", "change", "atompress", "select", "compositionstart", "compositionend"],
        extraProps: [String: String] = [:]
    ) -> (Presenter, NodeView, TextArea) {
        _ = NSApplication.shared
        let made = ExactApp.shared.makeSession(label: "plain-atoms-mac")
        session = made
        let p = made.presenter
        var props: [String: String] = ["id": "editor", "value": text, "atoms": plainKinds, "atomFaces": faces]
        if let markup { props["markup"] = markup }
        for (k, v) in extraProps { props[k] = v }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "textarea", "props": props, "handlers": handlers],
            ["op": "create", "id": 3, "kind": "input", "props": ["value": ""], "handlers": ["focus"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 600.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 520.0, "h": 180.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 200.0, "w": 200.0, "h": 30.0],
        ]))
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        w.isReleasedWhenClosed = false
        w.contentView = p.viewport
        window = w
        let node = p.views[2]!
        let f = node.textArea as! TextArea
        w.makeFirstResponder(f)
        node.restyleMarkup()
        f.atomsChanged()
        f.undoManager?.removeAllActions()
        return (p, node, f)
    }

    private func attachments(_ f: TextArea) -> [AtomAttachment] {
        guard let manager = f.textLayoutManager else { return [] }
        manager.ensureLayout(for: manager.documentRange)
        f.layoutSubtreeIfNeeded()
        manager.textViewportLayoutController.layoutViewport()
        var out: [AtomAttachment] = []
        manager.enumerateTextLayoutFragments(from: manager.documentRange.location, options: [.ensuresLayout]) { fragment in
            guard let paragraph = fragment.textElement as? NSTextParagraph else { return true }
            let text = paragraph.attributedString
            text.enumerateAttribute(.attachment, in: NSRange(location: 0, length: text.length)) { value, _, _ in
                if let pill = value as? AtomAttachment { out.append(pill) }
            }
            return true
        }
        return out
    }

    func testPlainAtomEditorKeepsMarkdownLiteralAndDrawsPills() throws {
        for markup in [nil as String?, "none"] {
            let (p, node, f) = makeEditor(markup: markup)
            XCTAssertTrue(node.isNativeTextControl, "plain textarea with atoms keeps native chrome")
            XCTAssertNotNil(f.markup)
            XCTAssertEqual(f.string, plainSource)
            let pills = attachments(f)
            XCTAssertEqual(pills.map(\.atom.label), ["Ada", "A quote"])
            let storage = try XCTUnwrap(f.textStorage)
            var hasHidden = false
            storage.enumerateAttribute(.markupHidden, in: NSRange(location: 0, length: storage.length)) { value, _, _ in
                if value != nil { hasHidden = true }
            }
            XCTAssertFalse(hasHidden, "plain-atom editor hides no Markdown syntax")
            XCTAssertEqual(f.accessibilityValue(), "🐈 *word* Ada Lovelace A quote [site](/elsewhere) `code`\n# heading\n- item")
            // On macOS, atom accessibility elements sit on the field's host (LLP 1045.000 D8).
            let host = try XCTUnwrap(p.views[1])
            let elements = host.accessibilityChildren()?.compactMap { $0 as? AtomElement } ?? []
            XCTAssertEqual(elements.map { $0.accessibilityLabel() }, ["Ada Lovelace", "A quote"])
            XCTAssertTrue(elements[0].accessibilityPerformPress())
            XCTAssertEqual(f.selectedRange(), utf16Range("@ada"))
            tearDown(); setUp()
        }
    }

    func testPlainAtomEditorReturnInsertsLiteralNewlineWithoutListContinuation() {
        let (_, _, f) = makeEditor()
        let end = (f.string as NSString).length
        f.setSelectedRange(NSRange(location: end, length: 0))
        f.insertNewline(nil)
        XCTAssertEqual(f.string, plainSource + "\n", "Return after `- item` must not continue a Markdown list")
    }

    func testPlainAtomEditorFormattingCommandsAreNoOpsAndSelectionReportsUnavailable() throws {
        let (p, node, f) = makeEditor()
        let mention = utf16Range("@ada")
        f.setSelectedRange(mention)
        XCTAssertFalse(node.formatMarkup("bold"))
        XCTAssertFalse(node.formatMarkup("italic"))
        XCTAssertFalse(node.formatMarkup("link", argument: "https://example.com"))
        p.formatElement(["editor", "bold"])
        XCTAssertEqual(f.string, plainSource)
        let facts = try XCTUnwrap(MarkupCommands.selection(f.string, range: mention, atoms: AtomHandle.of(node.markdownAtoms)))
        XCTAssertTrue(facts.contains(#""atom":"@ada""#), facts)
        XCTAssertTrue(facts.contains(#""formats":"""#), facts)
        XCTAssertTrue(facts.contains("bold") && facts.contains("newline"), facts)
    }

    func testPlainAtomEditorCaretDeleteUndoCopyAndCopyPlainText() throws {
        let (_, _, f) = makeEditor()
        let mention = utf16Range("@ada")
        let mEnd = NSMaxRange(mention)
        f.setSelectedRange(NSRange(location: mEnd, length: 0))
        f.doCommand(by: #selector(NSResponder.moveLeft(_:)))
        XCTAssertEqual(f.selectedRange(), NSRange(location: mention.location, length: 0))
        f.doCommand(by: #selector(NSResponder.moveRight(_:)))
        XCTAssertEqual(f.selectedRange(), NSRange(location: mEnd, length: 0))

        // Copy copies raw source; Copy Plain Text keeps `*word*` literal and uses pill label.
        let wordAndMention = NSRange(location: 3, length: mEnd - 3)
        f.setSelectedRange(wordAndMention)
        f.copy(nil)
        XCTAssertEqual(NSPasteboard.general.string(forType: .string), "*word* @ada")
        f.copyPlainText(nil)
        XCTAssertEqual(NSPasteboard.general.string(forType: .string), "*word* Ada")

        // Backspace deletes the whole pill source in one undo step; Undo restores it.
        f.setSelectedRange(NSRange(location: mEnd, length: 0))
        f.doCommand(by: #selector(NSResponder.deleteBackward(_:)))
        XCTAssertEqual(f.string, plainSource.replacingOccurrences(of: "@ada", with: ""))
        f.breakUndoCoalescing()
        try XCTUnwrap(f.undoManager).undo()
        XCTAssertEqual(f.string, plainSource)
    }

    func testPlainAtomEditorCompositionEventsAndCommitRestyle() {
        let (p, node, f) = makeEditor(text: "Hi  now")
        var log: [String] = []
        p.fieldSelections.onCompositionStart = { _, value in log.append("start:\(value)") }
        p.fieldSelections.onCompositionEnd = { _, value in log.append("end:\(value)") }
        p.onInput = { _, value in node.applyProps(set: ["value": value], clear: []) }
        XCTAssertTrue(node.supportsCompositionEvents)
        f.setSelectedRange(NSRange(location: 3, length: 0))
        f.setMarkedText("@ada", selectedRange: NSRange(location: 4, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertEqual(log, ["start:Hi  now"])
        f.unmarkText()
        XCTAssertEqual(log, ["start:Hi  now", "end:Hi @ada now"])
        XCTAssertEqual(attachments(f).map(\.atom.label), ["Ada"], "committed IME text restyles into an atom pill")
    }

    func testPlainAtomEditorModeToggleBetweenMarkdownAndPlainRestyles() throws {
        let (p, node, f) = makeEditor(text: "*word*\n\n@ada ", markup: "markdown")
        let end = (f.string as NSString).length
        f.setSelectedRange(NSRange(location: end, length: 0))
        node.restyleMarkup()
        let storage = try XCTUnwrap(f.textStorage)
        XCTAssertNotNil(storage.attribute(.markupHidden, at: 0, effectiveRange: nil), "Markdown hides `*` outside selection")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["markup": "none"]]]))
        XCTAssertNil(storage.attribute(.markupHidden, at: 0, effectiveRange: nil), "plain-atom mode shows literal `*`")
        XCTAssertEqual(attachments(f).map(\.atom.label), ["Ada"])
        XCTAssertTrue(node.hasPlainAtoms)
    }

    func testPlainAtomReaderSetSelectionRangeReportsSourceOffsets() {
        let made = ExactApp.shared.makeSession(label: "plain-atom-select-mac")
        session = made
        let p = made.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["id": "reader-sample", "text": "@ada example", "atoms": plainKinds, "atomFaces": plainFaces], "style": ["user_select": "text"], "handlers": ["selectionchange"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 100.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 360.0, "h": 40.0],
        ]))
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 100), styleMask: [.titled], backing: .buffered, defer: false)
        w.isReleasedWhenClosed = false
        w.contentView = p.viewport
        window = w
        var reported: [(String, Int, Int)] = []
        p.onSelectionChange = { _, text, start, end, _ in reported.append((text, start, end)) }
        p.fieldSelections.setSelectionRange(["reader-sample", 5, 12])
        XCTAssertEqual(reported.last?.0, "example")
        XCTAssertEqual(reported.last?.1, 5)
        XCTAssertEqual(reported.last?.2, 12)
    }
}
#elseif os(iOS)
import UIKit

@MainActor
final class PlainAtomEditorIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?

    override func setUp() { super.setUp(); ExactMarkdown.install() }
    override func tearDown() {
        window?.endEditing(true)
        window?.isHidden = true
        window = nil
        session?.destroy()
        session = nil
        super.tearDown()
    }

    private func makeField(
        text: String = plainSource,
        markup: String? = nil,
        faces: String = plainFaces,
        handlers: [String] = ["input", "change", "atompress", "select", "compositionstart", "compositionend"]
    ) -> (Presenter, NodeView, TextArea) {
        let made = ExactApp.shared.makeSession(label: "plain-atoms-ios")
        session = made
        let p = made.presenter
        let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 600, height: 300))
        p.viewport.frame = win.bounds
        win.addSubview(p.viewport)
        win.makeKeyAndVisible()
        window = win
        var props: [String: String] = ["id": "editor", "value": text, "atoms": plainKinds, "atomFaces": faces]
        if let markup { props["markup"] = markup }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "textarea", "props": props, "handlers": handlers],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 600.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 560.0, "h": 160.0],
        ]))
        let node = p.views[2]!, f = node.textArea as! TextArea
        XCTAssertTrue(f.becomeFirstResponder())
        node.restyleMarkup()
        f.atomsChanged()
        f.undoManager?.removeAllActions()
        return (p, node, f)
    }

    func testPlainAtomEditorKeepsMarkdownLiteralDrawsPillsAndAccessibility() throws {
        for markup in [nil as String?, "none"] {
            let (_, node, f) = makeField(markup: markup)
            XCTAssertTrue(node.isNativeTextControl)
            XCTAssertNotNil(f.markup)
            XCTAssertEqual(f.text, plainSource)
            var hasHidden = false
            f.textStorage.enumerateAttribute(.markupHidden, in: NSRange(location: 0, length: f.textStorage.length)) { value, _, _ in
                if value != nil { hasHidden = true }
            }
            XCTAssertFalse(hasHidden, "plain-atom editor hides no Markdown syntax")
            XCTAssertEqual(f.accessibilityValue, "🐈 *word* Ada Lovelace A quote [site](/elsewhere) `code`\n# heading\n- item")
            let elements = try XCTUnwrap(node.accessibilityElements)
            let atoms = elements.compactMap { $0 as? AtomElement }
            XCTAssertEqual(atoms.map(\.accessibilityLabel), ["Ada Lovelace", "A quote"])
            XCTAssertTrue(atoms[0].accessibilityActivate())
            XCTAssertEqual(f.selectedRange, utf16Range("@ada"))
            tearDown(); setUp()
        }
    }

    func testPlainAtomEditorReturnMenuKeyCommandsAndCopyPlainText() throws {
        let (_, node, f) = makeField()
        let end = (f.text as NSString).length
        f.selectedRange = NSRange(location: end, length: 0)
        f.insertText("\n")
        XCTAssertEqual(f.text, plainSource + "\n", "Return after `- item` must not continue a Markdown list")

        // Formatting commands are refused; hardware key commands expose only Copy Plain Text.
        XCTAssertFalse(node.formatMarkup("bold"))
        let titles = (f.keyCommands ?? []).map(\.title)
        XCTAssertTrue(titles.contains("Copy Plain Text"), "\(titles)")
        XCTAssertFalse(titles.contains("Bold"), "\(titles)")
        XCTAssertFalse(titles.contains("Italic"), "\(titles)")
        XCTAssertFalse(titles.contains("Link"), "\(titles)")

        // Edit menu offers no Markdown submenu; Copy Plain Text appears only with a non-empty selection.
        XCTAssertNil(node.markdownMenu(f, editMenuForTextIn: NSRange(location: 0, length: 0), suggestedActions: []))
        let menu = try XCTUnwrap(node.markdownMenu(f, editMenuForTextIn: NSRange(location: 0, length: 5), suggestedActions: []))
        XCTAssertEqual(menu.children.map(\.title), ["Copy Plain Text"])

        // Copy copies raw source; Copy Plain Text keeps `*word*` literal and replaces pills with labels.
        let pasteboard = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: pasteboard.name) }
        f.pasteboard = pasteboard
        let mention = utf16Range("@ada")
        f.selectedRange = NSRange(location: 3, length: NSMaxRange(mention) - 3)
        f.copy(nil)
        XCTAssertEqual(pasteboard.string, "*word* @ada")
        f.copyPlainText()
        XCTAssertEqual(pasteboard.string, "*word* Ada")

        let facts = try XCTUnwrap(MarkupCommands.selection(f.text ?? "", range: mention, atoms: AtomHandle.of(node.markdownAtoms)))
        XCTAssertTrue(facts.contains(#""atom":"@ada""#), facts)
        XCTAssertTrue(facts.contains("bold") && facts.contains("newline"), facts)
    }

    func testPlainAtomEditorDeleteUndoAndDynamicFaces() throws {
        let (p, node, f) = makeField()
        let mention = utf16Range("@ada")
        f.selectedRange = NSRange(location: NSMaxRange(mention), length: 0)
        // UIKit's smart delete collapses the two spaces left around the removed atom.
        f.deleteBackward()
        XCTAssertEqual(f.text, plainSource.replacingOccurrences(of: "@ada ", with: ""))
        try XCTUnwrap(f.undoManager).undo()
        XCTAssertEqual(f.text, plainSource)

        let element = try XCTUnwrap(node.accessibilityElements?.compactMap { $0 as? AtomElement }.first)
        p.apply(wireBatch([["op": "props", "id": 2, "set": [
            "atomFaces": #"[{"source":"@ada","label":"Ada L.","icon":"","title":"Mention","ariaLabel":"Ada L."}]"#
        ]]]))
        waitFor("plain-atom element relabels in place") {
            node.accessibilityElements?.compactMap { $0 as? AtomElement }.first?.accessibilityLabel == "Ada L."
        }
        XCTAssertTrue(node.accessibilityElements?.compactMap { $0 as? AtomElement }.first === element)
    }

    func testPlainAtomEditorCompositionEventsAndCommitRestyle() {
        let (p, node, f) = makeField(text: "Hi  now")
        var log: [String] = []
        p.fieldSelections.onCompositionStart = { _, value in log.append("start:\(value)") }
        p.fieldSelections.onCompositionEnd = { _, value in log.append("end:\(value)") }
        p.onInput = { _, value in node.applyProps(set: ["value": value], clear: []) }
        XCTAssertTrue(node.supportsCompositionEvents)
        f.selectedRange = NSRange(location: 3, length: 0)
        f.setMarkedText("@ada", selectedRange: NSRange(location: 4, length: 0))
        XCTAssertEqual(log, ["start:Hi  now"])
        f.unmarkText()
        XCTAssertEqual(log, ["start:Hi  now", "end:Hi @ada now"])
        XCTAssertEqual((f.textStorage.attribute(.markupAtom, at: 3, effectiveRange: nil) as? MarkupAtom)?.label, "Ada")
    }

    func testPlainAtomReaderSelectionSourceOffsetsOnIOS() throws {
        let made = ExactApp.shared.makeSession(label: "plain-atom-select-ios")
        session = made
        let p = made.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["id": "reader-sample", "text": "@ada example", "atoms": plainKinds, "atomFaces": plainFaces]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 100.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 360.0, "h": 40.0],
        ]))
        let node = try XCTUnwrap(p.views[2])
        let lo = node.shapedOffset(5, end: false)
        let hi = node.shapedOffset(12, end: true)
        let got = try XCTUnwrap(SelectableText.sourceSelection(in: node, shaped: NSRange(location: lo, length: hi - lo)))
        XCTAssertEqual(got.text, "example")
        XCTAssertEqual(got.range, NSRange(location: 5, length: 7))
    }
}
#endif
