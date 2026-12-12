// @ref LLP 1047.001 D4 — Markdown (LLP 1045) is a linked capability: its
// implementation is the `ExactMarkdown` module, which an app's composition
// links only when its plan has `markup="markdown"`, and installs here. The
// core names no Markdown type; without the module, a plan that uses
// Markdown is refused at boot (`Unlinked("markdown")`), so nothing below is
// asked, and each forwarder answers as an app without Markdown would.
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

/// What the core asks of the Markdown capability.
package protocol MarkdownCapability: AnyObject {
    /// `source` as display runs over `base` (the node's run); `color` its ink.
    /// `boldText`: Bold Text weights `base` (LLP 1115.000 D12.3), so a
    /// piece's own weight (bold) takes the same step.
    func expand(_ source: String, base: Run, lineHeightRatio: Double?, color: [Double]?, boldText: Bool, atoms: MarkdownAtoms) -> [Run]
    /// A text area's `source` as its editor lays it out, over `base`, for
    /// measuring: `reveal` is the focused field's selection (nil when
    /// unfocused), each atom's pill a box no wider than `width`, its runs'
    /// fonts by `font`.
    func editorRuns(_ source: String, base: Run, atoms: MarkdownAtoms, width: CGFloat?, reveal: NSRange?, font: (Run) -> PlatformFont) -> [Run]
    /// A Markdown text area's styler.
    func editor() -> MarkdownEditing
    /// `range` (UTF-16, the whole source when nil) of `source` without its
    /// Markdown syntax (or literal source when `plain` is true), each atom the
    /// whole source recognizes inside it its label (Copy Plain Text); or,
    /// `spoken`, what VoiceOver reads: the whole source as the reader draws it,
    /// each atom its accessible name, `range` unread. `atoms` and `faces` are
    /// the node's (LLP 1045.000).
    func plain(_ source: String, range: NSRange?, atoms: String, faces: String, plain: Bool, spoken: Bool) -> String?
    /// Apply a formatting command to `node`'s editor.
    func format(_ node: NodeView, command: String, argument: String, selection: NSRange?) -> Bool
    /// Toggle the task checkbox at `range` without stealing focus or moving selection (LLP 1045 D5/D6, #2418).
    func toggleTask(_ node: NodeView, at range: NSRange) -> Bool
    /// Ask for a link and apply it to `node`'s selection.
    func editLink(_ node: NodeView)
    /// Tell the app what the selection's Markdown is.
    func publishSelection(_ node: NodeView, force: Bool)
    /// Restyle `node`'s editor for its text and selection; `selectionMoved`
    /// when the call is for a moved selection.
    func restyle(_ node: NodeView, selectionMoved: Bool)
    /// The `formatElement` command (LLP 1045 D6).
    func formatElement(_ presenter: Presenter, _ args: [Any])
    /// `runs` with each atom's icon split out as its own run, inside the
    /// atom's direction isolate (LLP 1045.000 D4); a picture still loading
    /// tells `node` when it arrives.
    func atomIcons(_ engine: TextEngine, _ runs: [Run], node: NodeView?) -> [Run]
    /// The paint record of a run's atom icon.
    func atomIcon(_ icon: AtomIconRun) -> any TextAtomIconPainting
    #if os(iOS) || os(tvOS)
    /// The edit menu's Markdown items for `textView`.
    func menu(_ node: NodeView, _ textView: UITextView, range: NSRange, suggested: [UIMenuElement]) -> UIMenu?
    #endif
}

package extension MarkdownCapability {
    func plain(_ source: String, range: NSRange?, atoms: String, faces: String, spoken: Bool) -> String? {
        plain(source, range: range, atoms: atoms, faces: faces, plain: false, spoken: spoken)
    }
}

/// A Markdown text area's styler, as the core's text areas see it.
package protocol MarkdownEditing: AnyObject {
    /// The editor is changing the text (an edit of its own).
    var applying: Bool { get set }
    /// The editor is changing attributes (a restyle).
    var styling: Bool { get }
    /// The selection to restore when focus returns.
    var bookmark: NSRange? { get set }
    /// A press is placing the selection: a caret it puts beside hidden
    /// syntax lands after it, and the field keeps the layout the press
    /// began on until it ends.
    var pressing: Bool { get set }
    /// The selection whose blocks are frozen on screen while `pressing` is true
    /// (nil when the field was unfocused as the press began).
    var frozenReveal: NSRange? { get }
    /// Carry `frozenReveal` through `edit` while running `mutate`, suppressing
    /// duplicate storage-notification carry during the mutation.
    func carryingFrozenReveal(through edit: FieldTextEdit, filtered: Bool, _ mutate: () -> Void)
    /// The attributes plain typing takes.
    var plainAttributes: [NSAttributedString.Key: Any] { get }
    /// The `paragraphDirs` its last restyle drew (LLP 1045 D11).
    var paragraphDirs: String { get }
    /// The node's `atoms`, `atomFaces` and `atomStyles` as its last restyle
    /// drew them (LLP 1045.000 D2).
    var atoms: MarkdownAtoms { get }
    /// The base direction of the line holding `location`, as drawn: an empty
    /// editor's placeholder takes its first line's (LLP 1045 D11).
    func direction(at location: Int) -> NSWritingDirection
    /// Remove every Markdown attribute.
    func detach(_ storage: NSTextStorage)
    /// Where a person's selection change from `old` to `new` lands beside a
    /// hidden link destination (LLP 1045 D5); `press` when the selection came
    /// from a pointer press rather than keys or a script.
    func place(_ new: NSRange, from old: NSRange?, in storage: NSAttributedString, press: Bool) -> NSRange
    /// The caret a native move or deletion should start from: the other
    /// edge of a hidden run the caret sits at, on the side it moves to; nil
    /// when it starts where it is.
    func crossing(_ caret: Int, backward: Bool, in storage: NSAttributedString) -> Int?
    /// A native replacement of `range` by `text` as the editor's rules make
    /// it: hidden source stays, and only the visible parts change. `selection`
    /// is the live selection, so only genuine Select All owns hidden source
    /// and a collapsed selection with a directional deletion `intent`
    /// identifies deletions beside a link's `[`. Nil when the native edit is
    /// already that.
    func rewrite(_ range: NSRange, with text: String, selection: NSRange, intent: MarkupEditIntent, in storage: NSAttributedString) -> MarkupRewrite?
    /// The source a copy of `range` takes.
    func copyRange(_ range: NSRange, in storage: NSAttributedString) -> NSRange
    /// The least width of the line that starts at `index` (`TextAreaContainer`):
    /// its indent plus the width of the first cluster or box it shows after any
    /// leading fillers, rounded up to a whole point, or zero when the line has
    /// none. `line` is the container's width, which bounds an atom's pill.
    func leastLineWidth(at index: Int, in storage: NSAttributedString, line: CGFloat) -> CGFloat
    /// Whether `storage` needs `TextAreaContainer`'s non-rectangular layout
    /// path at container width `line` and `available` (width minus
    /// line-fragment padding): vertical tabs, indented tabs, or fillers beside
    /// a cluster or box wider than `available`.
    func needsLineWidening(in storage: NSAttributedString, line: CGFloat, available: CGFloat) -> Bool
}

extension MarkdownEditing {
    package func rewrite(_ range: NSRange, with text: String, selection: NSRange, in storage: NSAttributedString) -> MarkupRewrite? {
        rewrite(range, with: text, selection: selection, intent: .replace, in: storage)
    }
}

/// Whether a native edit is a directional deletion command (Backspace or
/// forward Delete), which may step past a protected link `[` to delete the
/// adjacent visible grapheme, or an ordinary replacement/composition whose
/// empty text must never reach outside its requested range.
package enum MarkupEditIntent {
    case replace
    case deleteBackward
    case deleteForward
}

/// An edit the Markdown editor makes in place of a native one: replacements
/// in ascending order, and the caret after them (nil: unchanged).
package struct MarkupRewrite {
    package var edits: [(range: NSRange, text: String)]
    package var caret: Int?
    package init(edits: [(range: NSRange, text: String)], caret: Int?) {
        self.edits = edits
        self.caret = caret
    }
}

/// A Markdown node's inline atoms (LLP 1045.000 D2), as its props hold them:
/// the compiled kinds, the app's faces, and its kinds' paint rows. Empty
/// kinds are none.
package struct MarkdownAtoms: Hashable {
    package var kinds = ""
    package var faces = ""
    package var styles = ""
    /// The appearance a pill is drawn for: dark, and Increase Contrast;
    /// and whether a selected one is emphasized (its window is key).
    package var dark = false
    package var contrast = false
    package var emphasized = true
    /// A reader's lines run right to left, its node's `direction`: a pill
    /// whose face pins none is isolated in it (LLP 1045.000 D4).
    package var rtl = false
    /// The source offset where the atom under the pointer starts, or -1:
    /// its kind's `:hover` paint draws on it.
    package var hovered = -1
    /// Literal-source atom matching without Markdown parsing (LLP 1045.000).
    package var plain = false
    package init(kinds: String = "", faces: String = "", styles: String = "", dark: Bool = false, contrast: Bool = false, rtl: Bool = false, plain: Bool = false) {
        (self.kinds, self.faces, self.styles, self.dark, self.contrast, self.rtl, self.plain) = (kinds, faces, styles, dark, contrast, rtl, plain)
    }
    package var isEmpty: Bool { kinds.isEmpty || kinds == "[]" }
}

/// One inline atom in a Markdown editor's storage, the value of its
/// `.markupAtom` run (LLP 1045.000): what its pill draws and what a press on
/// it reports. A new object each restyle, so equal neighbours stay two runs.
package final class MarkupAtom: NSObject {
    package let kind: String, label: String, icon: String, title: String, role: String, href: String
    /// Its paint, as `TextEngine.color` reads it (RGBA, and a face's colour
    /// in its own space after them): its face's `color` and
    /// `backgroundColor`, else its kind's `color` and `background-color`;
    /// nil where neither says.
    package let ink: [Double]?, background: [Double]?
    /// The selection covers it: drawn in the selection's colour (D4),
    /// emphasized or not.
    package let selected: Bool, emphasized: Bool
    package let dark: Bool, contrast: Bool
    /// Its face's direction, `ltr` or `rtl`, which lays out its icon and
    /// label (D4); empty to follow its line's.
    package let direction: String
    /// Its face's `ariaLabel`; empty for its label.
    package let ariaLabel: String
    /// The selection is exactly it, and the pointer is over it: its kind's
    /// `:checked` and `:hover` paint draw on it.
    package var exact = false, hovered = false
    /// What its kind's style says of the pill, in px: its inline padding
    /// (`em` of the label's size when `paddingEm`), nil for the
    /// platform's; its border's width and colour (nil the ink); its corner
    /// radius, nil for the platform's; its ring's width, colour (nil the
    /// ink) and offset; and whether its label is underlined.
    package var padding: CGFloat?, paddingEm = false
    /// Its icon's side and the space between it and its label, in px
    /// (`em` of the label's size when `iconSizeEm`, `gapEm`); nil for the
    /// platform's, the text's cap height and a quarter of its size.
    package var iconSize: CGFloat?, iconSizeEm = false, gap: CGFloat?, gapEm = false
    package var borderWidth: CGFloat = 0, border: [Double]?
    package var radius: CGFloat?
    package var ring: CGFloat = 0, ringInk: [Double]?, ringOffset: CGFloat = 0
    package var underline = false
    /// Its kind's `:checked` paint gives a fill (an ink): exactly selected,
    /// that one draws in place of the platform's selected look.
    package var ownsSelectedFill = false, ownsSelectedInk = false
    /// The field it is drawn in, whose app's files its icon is read from
    /// and which draws it again when the icon arrives.
    package weak var node: NodeView?
    package init(kind: String, label: String, icon: String, title: String, role: String, href: String, ink: [Double]?, background: [Double]?,
                 selected: Bool, emphasized: Bool = true, dark: Bool, contrast: Bool, direction: String = "", ariaLabel: String = "") {
        (self.kind, self.label, self.icon, self.title, self.role, self.href) = (kind, label, icon, title, role, href)
        (self.ink, self.background, self.selected, self.emphasized, self.dark, self.contrast) = (ink, background, selected, emphasized, dark, contrast)
        (self.direction, self.ariaLabel) = (direction, ariaLabel)
    }
    /// What assistive technology reads it as (D8): its `ariaLabel`, else its label.
    package var spokenName: String { ariaLabel.isEmpty ? label : ariaLabel }
}

/// One task item's checkbox prefix in a Markdown editor's storage, the value
/// of its `.markupTask` run (LLP 1045 D5/D6, #2418). A new object each restyle,
/// so adjacent task lines never merge into one attributed run.
package final class MarkupTask: NSObject {
    package let checked: Bool
    package let label: String
    package let dark: Bool
    package let contrast: Bool
    package let accent: PlatformColor
    package let ink: PlatformColor
    package init(checked: Bool, label: String, dark: Bool, contrast: Bool, accent: PlatformColor, ink: PlatformColor) {
        (self.checked, self.label, self.dark, self.contrast, self.accent, self.ink) = (checked, label, dark, contrast, accent, ink)
    }
    /// What assistive technology names the checkbox: its task text, else "Task".
    package var spokenName: String { label.isEmpty ? "Task" : label }
}

extension NSAttributedString.Key {
    /// An inline atom's source (LLP 1045.000 §4): TextKit draws its first
    /// code unit as the pill and the rest as nothing; the storage keeps it.
    /// Its value is the atom's `MarkupAtom`.
    package static let markupAtom = NSAttributedString.Key("ExactMarkupAtom")
    /// A task item's prefix (`- [ ] `, `- [x] `; LLP 1045 D5/D6): TextKit
    /// draws its first code unit as a platform checkbox and the rest as nothing.
    /// Its value is the task's `MarkupTask`.
    package static let markupTask = NSAttributedString.Key("ExactMarkupTask")
    /// Source the Markdown editor keeps out of layout: a link's `](target)`
    /// (LLP 1045 D5), whose value is its link's index, and the syntax of
    /// each block the selection does not touch, whose value is
    /// `MarkupEditor.hiddenSyntax`. TextKit draws it as nothing; the storage
    /// keeps it.
    package static let markupHidden = NSAttributedString.Key("ExactMarkupHidden")
    /// The `[` of a link whose destination is hidden: an edit around the
    /// destination keeps it. Its value is the destination's.
    package static let markupOpener = NSAttributedString.Key("ExactMarkupOpener")
}

extension NSAttributedString {
    /// The text in `range` assistive technology reads: without what the
    /// editor hides, each atom its accessible name (LLP 1045.000 D8).
    package func shownText(in range: NSRange) -> String {
        let text = string as NSString
        var out = ""
        var at = range.location
        enumerateAttributes(in: range) { attributes, run, _ in
            let atom = attributes[.markupAtom] as? MarkupAtom
            guard attributes[.markupHidden] != nil || attributes[.markupTask] != nil || atom != nil else { return }
            out += text.substring(with: NSRange(location: at, length: run.location - at))
            // An atom's name, once, at its first code unit.
            if let atom, atomRange(at: run.location)?.location == run.location { out += atom.spokenName }
            at = NSMaxRange(run)
        }
        return out + text.substring(with: NSRange(location: at, length: NSMaxRange(range) - at))
    }
    /// Whether any source in `range` is hidden or drawn as an atom or task box.
    package func hidesSource(in range: NSRange) -> Bool {
        var found = false
        enumerateAttributes(in: range) { attributes, _, stop in
            if attributes[.markupHidden] != nil || attributes[.markupAtom] != nil || attributes[.markupTask] != nil { found = true; stop.pointee = true }
        }
        return found
    }
    /// The atom whose source holds `p` (`start <= p < end`).
    package func atomRange(at p: Int) -> NSRange? {
        guard p >= 0, p < length else { return nil }
        var run = NSRange()
        return attribute(.markupAtom, at: p, longestEffectiveRange: &run, in: NSRange(location: 0, length: length)) != nil ? run : nil
    }
    /// Each atom's source range and mark, in order.
    package var atomRuns: [(range: NSRange, atom: MarkupAtom)] {
        var out: [(NSRange, MarkupAtom)] = []
        enumerateAttribute(.markupAtom, in: NSRange(location: 0, length: length)) { value, run, _ in
            if let atom = value as? MarkupAtom { out.append((run, atom)) }
        }
        return out
    }
    /// The task checkbox prefix whose source holds `p` (`start <= p < end`).
    package func taskRange(at p: Int) -> NSRange? {
        guard p >= 0, p < length else { return nil }
        var run = NSRange()
        return attribute(.markupTask, at: p, longestEffectiveRange: &run, in: NSRange(location: 0, length: length)) != nil ? run : nil
    }
    /// Each task checkbox prefix's source range and mark, in order.
    package var taskRuns: [(range: NSRange, task: MarkupTask)] {
        var out: [(NSRange, MarkupTask)] = []
        enumerateAttribute(.markupTask, in: NSRange(location: 0, length: length)) { value, run, _ in
            if let task = value as? MarkupTask { out.append((run, task)) }
        }
        return out
    }
}

/// The Markdown module, installed by the composition.
package enum MarkdownLink {
    package static var installed: MarkdownCapability?
}

extension ExactSession {
    /// Re-measure a `field-sizing: content` Markdown editor after its revealed
    /// syntax changed (LLP 1045 D3, D5).
    package func remeasureEditor(_ id: UInt32) {
        guard booted, state != .destroyed else { return }
        whenIdle(bound: true) { [weak self] in
            guard let self, state != .destroyed, let stamp = text.editorStamp(for: id) else { return }
            applyUnlessEmpty(runtime.textReady(index: stamp.index, generation: stamp.generation, revision: stamp.revision))
        }
    }

    /// Reconcile surviving Markdown editors with the committed text engine
    /// after a plan replacement so retained views claim their entries and
    /// remeasure when their drawn reveal disagrees with the candidate measure.
    func syncRetainedEditors() {
        for node in presenter.views.values where node.usesAtomMarkup {
            guard let f = node.textArea as? TextArea, let editor = f.markup else { continue }
            let reveal: NSRange?
            if editor.pressing {
                reveal = editor.frozenReveal
            } else {
                #if os(macOS)
                let selection = f.selectedRange()
                reveal = f.focused && selection.location != NSNotFound ? selection : nil
                #else
                let selection = f.selectedRange
                reveal = f.isFirstResponder && selection.location != NSNotFound ? selection : nil
                #endif
            }
            if node.updateEditorReveal(reveal, layoutChanged: false), node.style["field_sizing"]?.string == "content" {
                remeasureEditor(node.id)
            }
        }
    }
}

extension NodeView {
    /// Whether this node parses Markdown (`markup="markdown"`).
    package var isMarkdown: Bool { props["markup"] == "markdown" }
    /// Whether this node declares inline `atoms` without `markup="markdown"` (LLP 1045.000).
    package var hasPlainAtoms: Bool {
        !isMarkdown && (props["atoms"].map { !$0.isEmpty && $0 != "[]" } ?? false)
    }
    /// Whether this node renders or edits through the Markdown/atom capability.
    package var usesAtomMarkup: Bool { isMarkdown || hasPlainAtoms }
    /// Text alignment for plain-atom editors (natural for Markdown).
    package var markupAlignment: NSTextAlignment {
        guard !isMarkdown else { return .natural }
        #if os(macOS)
        return isNativeTextControl || style["text_align"] != nil ? fieldAlignment : .natural
        #else
        return NSTextAlignment(rawValue: textAlignmentCode) ?? .left
        #endif
    }
    /// Its inline atoms (LLP 1045.000), as its props hold them, for the
    /// appearance it draws in.
    package var markdownAtoms: MarkdownAtoms {
        MarkdownAtoms(kinds: props["atoms"] ?? "", faces: props["atomFaces"] ?? "", styles: props["atomStyles"] ?? "",
                      dark: drawsDark, contrast: drawsHighContrast == true, plain: !isMarkdown)
    }
    @discardableResult func formatMarkup(_ command: String, argument: String = "", selection: NSRange? = nil) -> Bool {
        MarkdownLink.installed?.format(self, command: command, argument: argument, selection: selection) ?? false
    }
    @discardableResult package func toggleMarkupTask(at range: NSRange) -> Bool {
        MarkdownLink.installed?.toggleTask(self, at: range) ?? false
    }
    func editMarkupLink() { MarkdownLink.installed?.editLink(self) }
    func publishMarkupSelection(force: Bool = false) { MarkdownLink.installed?.publishSelection(self, force: force) }
    package func restyleMarkup(selectionMoved: Bool = false) {
        MarkdownLink.installed?.restyle(self, selectionMoved: selectionMoved)
        restyleDecorations()
    }
    /// The reveal its measure reads (`PresentedText`), keyed by view id and
    /// owned by its text view: a retiring view whose id a reloaded tree
    /// reuses leaves the new field's entry alone.
    package func claimEditorReveal() {
        guard let f = textArea as? TextArea else { return }
        text?.claimEditorReveal(id, owner: ObjectIdentifier(f))
    }
    package func setEditorReveal(_ reveal: NSRange?) {
        guard let f = textArea as? TextArea else { return }
        text?.setEditorReveal(id, owner: ObjectIdentifier(f), reveal)
    }
    package func updateEditorReveal(_ reveal: NSRange?, layoutChanged: Bool?) -> Bool {
        guard let f = textArea as? TextArea, let t = text else { return false }
        return t.updateEditorReveal(id, owner: ObjectIdentifier(f), reveal, layoutChanged: layoutChanged)
    }
    package func clearEditorReveal() {
        guard let f = textArea as? TextArea else { return }
        text?.clearEditorReveal(id, owner: ObjectIdentifier(f))
    }
    /// The field's own direction is right to left: its `direction`, else the
    /// document's. A Markdown editor's line without a word takes it (LLP 1045 D11).
    package var markdownRTL: Bool { (style["direction"]?.string ?? presenter?.documentDirection ?? "ltr") == "rtl" }
    /// Restyle the editor when its props change what it draws but not its
    /// text, changes that come with no edit and so with no edit's restyle:
    /// new `paragraphDirs` (LLP 1045 D11), or new `atoms`, `atomFaces` or
    /// `atomStyles`, such as a face that follows an upload while its source
    /// stays (LLP 1045.000 D2). An unchanged prop is the very string the last
    /// restyle kept, so comparing it returns at once.
    func restyleMarkupProps() {
        guard let editor = (textArea as? TextArea)?.markup else { return }
        let drawn = editor.atoms
        guard editor.paragraphDirs != (isMarkdown ? props["paragraphDirs"] ?? "" : "") || drawn.kinds != props["atoms"] ?? ""
            || drawn.faces != props["atomFaces"] ?? "" || drawn.styles != props["atomStyles"] ?? ""
            || drawn.plain != !isMarkdown else { return }
        restyleMarkup()
    }
}

#if os(iOS) || os(tvOS)
extension NodeView {
    /// The edit menu, with Markdown's items for a Markdown editor (UITextViewDelegate).
    package func textView(_ textView: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
        MarkdownLink.installed?.menu(self, textView, range: range, suggested: suggestedActions)
    }
}
#endif

extension Presenter {
    func formatElement(_ args: [Any]) { MarkdownLink.installed?.formatElement(self, args) }
}
