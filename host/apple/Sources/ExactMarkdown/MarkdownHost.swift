// The Markdown capability (LLP 1047.001 D4; LLP 1045): an app's composition
// links this module only when its plan has `markup="markdown"`, and
// installs it before any session is made.
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif
import ExactKit

public enum ExactMarkdown {
    public static func install() { MarkdownLink.installed = MarkdownHost() }
}

final class MarkdownHost: MarkdownCapability {
    func atomIcons(_ engine: TextEngine, _ runs: [Run], node: NodeView?) -> [Run] { engine.atomIcons(runs, node: node) }
    func atomIcon(_ icon: AtomIconRun) -> any TextAtomIconPainting { TextAtomIcon(icon) }
    func expand(_ source: String, base: Run, lineHeightRatio: Double?, color: [Double]?, boldText: Bool, atoms: MarkdownAtoms) -> [Run] {
        MarkupRuns.expand(source, base: base, lineHeightRatio: lineHeightRatio, color: color, boldText: boldText, atoms: atoms)
    }
    func editorRuns(_ source: String, base: Run, atoms: MarkdownAtoms, width: CGFloat?, reveal: NSRange?, font: (Run) -> PlatformFont) -> [Run] {
        MarkupRuns.editor(source, base: base, atoms: atoms, width: width, reveal: reveal, font: font)
    }
    func editor() -> MarkdownEditing { MarkupEditor() }
    func plain(_ source: String, range: NSRange?, atoms: String, faces: String, plain: Bool, spoken: Bool) -> String? {
        MarkupCommands.plain(source, atoms: AtomHandle.of(MarkdownAtoms(kinds: atoms, faces: faces, plain: plain)), range: range, spoken: spoken)
    }
    func format(_ node: NodeView, command: String, argument: String, selection: NSRange?) -> Bool {
        node.markdownFormat(command, argument: argument, selection: selection)
    }
    func toggleTask(_ node: NodeView, at range: NSRange) -> Bool {
        node.markdownToggleTask(at: range)
    }
    func editLink(_ node: NodeView) { node.markdownEditLink() }
    func publishSelection(_ node: NodeView, force: Bool) { node.markdownPublishSelection(force: force) }
    func restyle(_ node: NodeView, selectionMoved: Bool) { node.markdownRestyle(selectionMoved: selectionMoved) }
    func formatElement(_ presenter: Presenter, _ args: [Any]) { presenter.markdownFormatElement(args) }
    #if os(iOS) || os(tvOS)
    func menu(_ node: NodeView, _ textView: UITextView, range: NSRange, suggested: [UIMenuElement]) -> UIMenu? {
        node.markdownMenu(textView, editMenuForTextIn: range, suggestedActions: suggested)
    }
    #endif
}
