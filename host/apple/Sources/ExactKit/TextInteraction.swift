// Paragraph input/AX projection. The run table owns identity; native elements
// are created only when accessibility requests them, never when mounting text.
import CoreText
#if os(macOS)
import AppKit
#else
import UIKit
#endif

extension Presenter {
    func hoverInline(_ id: UInt32?) {
        inlineHoverTransition &+= 1
        let generation = inlineHoverTransition
        let next = id.flatMap { inlineEnabled($0) ? $0 : nil }
        guard next != hoveredInline else { return }
        let old = hoveredInline
        hoveredInline = nil
        if let old, inlineText(old) != nil { onHover?(old, false) }
        // Only an admitted enter is hovered. A boundary callback that installs
        // another hit path supersedes this transition, including an empty one.
        guard inlineHoverTransition == generation else { return }
        if let next, inlineEnabled(next) {
            #if !os(macOS)
            guard leaveHoverForInline(for: next) else { return }
            #endif
            guard inlineHoverTransition == generation else { return }
            hoveredInline = next
            onHover?(next, true)
        }
    }
}

extension NodeView {
    func updateInlineInteraction() {
        #if os(macOS)
        syncHoverTracking()
        needsDisplay = true
        #else
        #if !os(tvOS)
        if inlineText.contains(where: { $0.handlers.contains("hover") }), hoverRecognizer == nil {
            let gesture = UIHoverGestureRecognizer(target: self, action: #selector(hovering(_:)))
            gesture.delaysTouchesBegan = false; gesture.delaysTouchesEnded = false; gesture.cancelsTouchesInView = false
            addGestureRecognizer(gesture); hoverRecognizer = gesture
        }
        #endif
        if !canRasterText { setNeedsDisplay() }
        #endif
    }
    // The source, whose UTF-16 offsets the runs' ranges index; selection reads it.
    package var paragraphText: String {
        props["text"] ?? inlineText.lazy.filter(\.paints).map(\.text).joined()
    }
    /// What a face draws of it: the runs `visibility` hides are left out, and an `aria-hidden` run is kept.
    var drawnParagraphText: String {
        if usesAtomMarkup, props["text"] != nil { return drawnContent }
        guard !inlineText.isEmpty else { return paragraphText }
        return inlineText.lazy.filter { $0.paints && $0.isVisibleForReading }.map(\.readingText).joined()
    }

    /// What is spoken of it: `drawnParagraphText` without the runs `aria-hidden` takes out or
    /// `excluding` names, each with the runs inside it.
    var spokenParagraphText: String { spokenParagraphText(excluding: []) }

    func spokenParagraphText(excluding: Set<UInt32>) -> String {
        if usesAtomMarkup, props["text"] != nil { return spokenContent }
        guard inlineText.contains(where: { $0.props["accessibilityElementsHidden"] == "true" || excluding.contains($0.id) }) else {
            return drawnParagraphText
        }
        return inlineText.lazy.filter { $0.paints && self.spokenRun($0, excluding: excluding) }.map(\.readingText).joined()
    }

    private func spokenRun(_ run: InlineText, excluding: Set<UInt32> = []) -> Bool {
        guard run.isVisibleForReading else { return false }
        return !(presenter?.inlineHiddenFromAccessibility(run, excluding: excluding)
            ?? (run.props["accessibilityElementsHidden"] == "true" || excluding.contains(run.id)))
    }

    /// `text`, the slice of this paragraph's shaped text (`paragraphSpec`)
    /// from UTF-16 offset `start`, as it is copied: each image's U+FFFC its
    /// `aria-label` (LLP 1011.002 D4), omitting atom icons, their joiners, and
    /// synthetic soft hyphens inserted by automatic hyphenation.
    package func copiedText(_ text: String, from start: Int) -> String {
        let spec = paragraphSpec()
        let runs = spec.runs, inserted = spec.source.inserted
        let hasBoxes = runs.contains(where: { $0.box != nil })
        guard hasBoxes || !inserted.isEmpty else { return text }
        let slice = NSMutableString(string: text)
        let selection = NSRange(location: start, length: slice.length)
        var replacements: [(NSRange, String)] = []
        if hasBoxes {
            var labels = inlineText.lazy.filter { $0.lightRun.box != nil }.map { $0.boxShown ? $0.readingText : "" }.makeIterator()
            var at = 0
            for run in runs {
                defer { at += run.text.utf16.count }
                guard run.box != nil else { continue }
                let label = run.atomIcon == nil ? labels.next() ?? "" : ""
                // The two joiners belong to the icon, not to the authored label.
                let extent = run.atomIcon == nil ? NSRange(location: at, length: 1) : NSRange(location: at - 1, length: 3)
                let overlap = NSIntersectionRange(selection, extent)
                if overlap.length > 0 { replacements.append((NSRange(location: overlap.location - start, length: overlap.length), label)) }
            }
        }
        let end = NSMaxRange(selection)
        for at in inserted where at >= start && at < end {
            replacements.append((NSRange(location: at - start, length: 1), ""))
        }
        guard !replacements.isEmpty else { return text }
        replacements.sort { $0.0.location > $1.0.location }
        for (range, label) in replacements { slice.replaceCharacters(in: range, with: label) }
        return slice as String
    }

    /// The spoken words in `range` of `source`, an image in the text left out. `unshown`: every
    /// painted run in it, an image as its label, for a hidden target a relation names (`referencedLabel`).
    func spokenInlineText(in range: NSRange, source: NSString, unshown: Bool = false) -> String {
        inlineText.lazy.filter { $0.paints && (unshown || (!$0.hidden && self.spokenRun($0))) }.compactMap { run -> String? in
            let drawn = NSRange(location: run.range.location, length: run.text.utf16.count)
            let overlap = NSIntersectionRange(drawn, range)
            guard overlap.length > 0 else { return nil }
            return run.lightRun.box == nil ? source.substring(with: overlap) : run.readingText
        }.joined()
    }
    /// A heading's level, 1–6, which is what assistive technology is told:
    /// its `aria-level`, else ARIA's default 2 (LLP 1115 D3 styles it as
    /// level 2 too). Only a text with `role="heading"` is a heading: an
    /// `aria-level` alone is not one, on any host (LLP 1115.000 D12.5,
    /// the kernel's `Props::heading`); nil for any other text.
    var headingLevel: Int? {
        guard props["accessibilityRole"] == "heading" else { return nil }
        if let level = Int(props["accessibilityHeadingLevel"] ?? ""), (1...6).contains(level) { return level }
        return 2
    }
    /// A heading by its role, which is what the iOS bar takes for a route's
    /// title: an `aria-level` with no `role="heading"` is not one there (LLP
    /// 1115.000 D12.5), as it has no heading style on any host.
    package var isHeading: Bool { isParagraph && props["accessibilityRole"] == "heading" }
    /// @ref LLP 1116.019 — what a labelled text shows, as its value: an
    /// `aria-label` names the text, and the words it shows are still spoken
    /// after the name, as a hand-built readout's `accessibilityLabel` and
    /// `accessibilityValue` are ("Elapsed time, 1:05.32"). Nil without a
    /// label, or where the label is the same words.
    var spokenValue: String? {
        guard let label = props["accessibilityLabel"], !label.isEmpty else { return nil }
        let words = spokenParagraphText.trimmingCharacters(in: .whitespacesAndNewlines)
        return words.isEmpty || words == label ? nil : words
    }
    /// Whether every visible painted word in this paragraph is `aria-hidden`, with
    /// no authored label or exposed inline/atom child, so it has nothing to say.
    var allWordsAriaHidden: Bool {
        isParagraph && authoredLabel == nil && !inlineText.isEmpty
            && !drawnParagraphText.isEmpty && spokenParagraphText.isEmpty
            && interactiveRuns.isEmpty && !hasReaderAtoms
    }

    func updateTextAccessibility() {
        guard isParagraph else { return }
        let hiddenAll = allWordsAriaHidden
        let label = props["accessibilityLabel"] ?? spokenParagraphText
        #if os(macOS)
        // A live-region or dialog role is a group holding these words (`updateRoleAccessibility`).
        guard groupSubrole == nil else {
            setAccessibilityElement(!hiddenAll)
            lastAccessibilityWrite.text = nil
            return
        }
        // Each AppKit setter asks the view for its attribute names, and a
        // list's scroll rewrites every paragraph it rebinds or makes: what
        // is written again only differs. `updateRoleAccessibility` and a
        // label of the props' forget what was written when they write over it.
        let level = headingLevel
        let written = TextAccessibilityWrite(
            element: !hiddenAll,
            heading: hiddenAll ? nil : level,
            value: hiddenAll ? nil : (level == nil ? spokenValue ?? label : nil),
            label: hiddenAll ? "" : label
        )
        let last = lastAccessibilityWrite.text
        guard last != written else { return }
        if hiddenAll {
            setAccessibilityElement(false)
            if accessibilitySubrole() != nil { setAccessibilitySubrole(nil) }
            setAccessibilityValue(nil)
            setAccessibilityLabel(nil)
            lastAccessibilityWrite.text = written
            return
        }
        // A paragraph rebound to another item (a list's row) keeps its role: only its words are written.
        let role = last == nil || last?.element == false || (last?.heading == nil) != (level == nil)
        if role {
            setAccessibilityElement(true)
            if accessibilitySubrole() != nil { setAccessibilitySubrole(nil) }
        }
        if let level {
            // The heading role WebKit exposes (AppKit's constant from macOS
            // 26), its level the value, as a `<h1>`–`<h6>` has on the web.
            if role { setAccessibilityRole(NSAccessibility.Role(rawValue: "AXHeading")) }
            if role || last?.heading != level { setAccessibilityValue(level) }
        } else {
            if role { setAccessibilityRole(.staticText) }
            if role || last?.value != written.value { setAccessibilityValue(written.value) }
        }
        if role || last?.label != label { setAccessibilityLabel(label) }
        lastAccessibilityWrite.text = written
        #else
        // UIKit does not visit a container's children when it is itself an
        // accessibility element. Expose the paragraph plus its link/atom targets.
        // An image in the text is read in its words (LLP 1011.002 D4): no run of its own.
        let wantElement = interactiveRuns.isEmpty && !hasReaderAtoms && !hiddenAll
        if heldAccessibilityElement != wantElement { isAccessibilityElement = wantElement }
        let currentTraits = heldAccessibilityTraits
        var nextTraits = currentTraits
        nextTraits.insert(.staticText)
        // A heading says so, as on the web and macOS (found by `tree --ax` parity, LLP 1080.002).
        if headingLevel != nil { nextTraits.insert(.header) } else { nextTraits.remove(.header) }
        if nextTraits != currentTraits { accessibilityTraits = nextTraits }
        if extras?.storedAccessibilityLabel != label { accessibilityLabel = label }
        let value = spokenValue
        if value != nil || (a11yDirty & A11yDirty.value) != 0 { accessibilityValue = value }
        #endif
    }
    func textAccessibilityChildren() -> [Any]? {
        #if os(macOS)
        // Made at the first ask and kept until the runs change (`inlineText`):
        // an element made per ask is invalid to another process, VoiceOver
        // included, as it is in a hand-built view (X78). A group-role
        // paragraph's words are kept the same way, and made again when it
        // becomes or stops being a group or, with no runs, its text changes.
        let key = inlineAccessibilityKey
        let children: [NSAccessibilityElement]
        let actionRuns = presenter?.chrome.inlineActionOwners.contains(id) == true ? interactiveRuns.map(\.id) : []
        if let kept = inlineAccessibility, kept.key == key, kept.actionRuns == actionRuns { children = kept.elements } else {
            children = key == nil ? (inlineElements() + readerAtomElements()) : groupElements()
            inlineAccessibility = (key, actionRuns, children)
        }
        return children.isEmpty && key == nil ? nil : children
        #else
        let runs = interactiveRuns, atoms = readerAtomElements()
        guard !runs.isEmpty || !atoms.isEmpty else { extras?.textAX = nil; return nil }
        // Keep the stops VoiceOver follows across repeated queries and reflow.
        let kept = extras?.textAX, lang = paragraphLanguage
        let language = lang.isEmpty ? nil : lang
        let label = props["accessibilityLabel"] ?? spokenParagraphText, value = spokenValue
        let traits: UIAccessibilityTraits = headingLevel != nil ? [.staticText, .header] : .staticText
        let paragraph: ParagraphAccessibility
        if let old = kept?.paragraph, old.accessibilityLabel == label, old.accessibilityValue == value,
           old.accessibilityLanguage == language, old.accessibilityTraits == traits { paragraph = old }
        else {
            paragraph = ParagraphAccessibility(owner: self)
            paragraph.accessibilityLabel = label; paragraph.accessibilityValue = value
            paragraph.accessibilityLanguage = language; paragraph.accessibilityTraits = traits
        }
        paragraph.accessibilityFrameInContainerSpace = contentBox()
        let text = paragraphText as NSString
        var links: [UInt32: InlineAccessibility] = [:], children: [Any] = [paragraph]
        for run in runs {
            let key = InlineAccessibility.Key(owner: self, run: run, text: text, language: language)
            let link: InlineAccessibility
            if let old = kept?.links[run.id], old.key == key { link = old }
            else { link = InlineAccessibility(owner: self, id: run.id, key: key) }
            links[run.id] = link; children.append(link)
        }
        more.textAX = (paragraph, links)
        return children + atoms
        #endif
    }
    /// The runs that are elements of their own: shown, pressing or named, and not taken out by
    /// `aria-hidden` on the run or on a run around it.
    private var interactiveRuns: [InlineText] {
        inlineText.filter { !$0.run(dark: drawsDark).hidden && (!($0.props["href"] ?? "").isEmpty || !$0.handlers.isEmpty || $0.props["accessibilityLabel"] != nil || $0.props["accessibilityActions"] != nil && hasReferencedAction(from: $0.id) || ["link", "button"].contains($0.props["accessibilityRole"] ?? "") || ownsMenu($0)) && presenter?.inlineHiddenFromAccessibility($0) != true }
    }
    /// A run with its own `contextPopover` is an element on macOS, whose
    /// show menu opens it (X77), as one with its own `contextmenu` is.
    private func ownsMenu(_ run: InlineText) -> Bool {
        #if os(macOS)
        return run.props["contextPopover"]?.isEmpty == false
        #else
        return false
        #endif
    }
    #if os(macOS)
    private func inlineElements() -> [InlineAccessibility] {
        let interactive = interactiveRuns
        guard !interactive.isEmpty else { return [] }
        let text = paragraphText as NSString
        return interactive.map { InlineAccessibility(owner: self, run: $0, text: text) }
    }
    /// What a paragraph's kept elements were made from besides its runs: nil
    /// unless its role is a group, then its text when it has no runs.
    private var inlineAccessibilityKey: String? {
        guard isParagraph, groupSubrole != nil else { return nil }
        return inlineText.isEmpty ? spokenParagraphText : ""
    }
    /// A paragraph whose role is a group (`updateRoleAccessibility`) holds
    /// its words as WebKit's does: a static text for each stretch between
    /// its links and the links themselves, in reading order, so no word is
    /// read twice.
    private func groupElements() -> [NSAccessibilityElement] {
        guard !inlineText.isEmpty else { return [ParagraphWords(owner: self, text: spokenParagraphText, runs: [])] + readerAtomElements() }
        let text = paragraphText as NSString
        let links = Set(interactiveRuns.map(\.id))
        let byId = Dictionary(uniqueKeysWithValues: inlineText.map { ($0.id, $0) })
        func insideLink(_ run: InlineText) -> Bool {
            var ancestor = byId[run.parent]
            while let current = ancestor {
                if links.contains(current.id) { return true }
                ancestor = byId[current.parent]
            }
            return false
        }
        var children: [NSAccessibilityElement] = [], words: [InlineText] = []
        func stretch() {
            let said = words.map(\.readingText).joined()
            if !said.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { children.append(ParagraphWords(owner: self, text: said, runs: words)) }
            words = []
        }
        for run in inlineText {
            if links.contains(run.id) { stretch(); children.append(InlineAccessibility(owner: self, run: run, text: text)) }
            else if run.paints, spokenRun(run), !insideLink(run) { words.append(run) }
        }
        stretch()
        return children
    }
    #endif
}

#if os(macOS)
/// What `updateTextAccessibility` last wrote of a paragraph: its heading
/// level (a static text without one), its value and its label.
struct TextAccessibilityWrite: Equatable {
    var element = true
    var heading: Int?
    var value: String?
    var label: String
}

/// Words a group-role paragraph holds: a static text of its runs `runs`
/// between two links, or its whole text when it has no runs.
private final class ParagraphWords: NSAccessibilityElement, InspectionOwned {
    weak var owner: NodeView?
    let runs: [UInt32]
    var inspectionViewId: UInt32? { owner?.id }
    init(owner: NodeView, text: String, runs: [InlineText]) {
        self.owner = owner; self.runs = runs.map(\.id)
        super.init()
        setAccessibilityParent(owner)
        setAccessibilityRole(.staticText)
        setAccessibilityValue(text)
        setAccessibilityLabel(text)
    }
    override func accessibilityFrame() -> NSRect {
        guard let owner, let window = owner.window else { return .zero }
        guard !runs.isEmpty else { return window.convertToScreen(owner.convert(owner.contentBox(), to: nil)) }
        let rect = runs.compactMap { owner.presenter?.inlineText($0) }.flatMap(owner.inlineRects).reduce(CGRect.null) { $0.union($1) }
        return rect.isNull ? .zero : window.convertToScreen(owner.convert(rect, to: nil))
    }
}
private final class InlineAccessibility: NSAccessibilityElement, InspectionOwned {
    weak var owner: NodeView?
    package let id: UInt32
    var inspectionViewId: UInt32? { id } // the run's own view (LLP 1080.002 D5)
    init(owner: NodeView, run: InlineText, text: NSString) {
        self.owner = owner; id = run.id
        super.init()
        setAccessibilityParent(owner)
        setAccessibilityRole(!(run.props["href"] ?? "").isEmpty || run.props["accessibilityRole"] == "link" ? .link : run.props["accessibilityRole"] == "button" ? .button : .staticText)
        setAccessibilityIdentifier(run.props["testId"])
        setAccessibilityLabel(owner.inlineName(run, text: text))
        if let href = run.props["href"] { setAccessibilityURL(URL(string: href)) }
    }
    override func accessibilityLabel() -> String? {
        guard let owner, let run = owner.presenter?.inlineText(id),
              run.props["accessibilityLabelledBy"] != nil else { return super.accessibilityLabel() }
        return owner.inlineName(run, text: owner.paragraphText as NSString)
    }
    override func accessibilityAttributeNames() -> [NSAccessibility.Attribute] {
        super.accessibilityAttributeNames() + [NSAccessibility.Attribute(rawValue: "AXLanguage"), .enabled]
    }
    override func accessibilityAttributeValue(_ attribute: NSAccessibility.Attribute) -> Any? {
        if attribute.rawValue == "AXLanguage" { return owner?.paragraphLanguage }
        if attribute == .enabled, owner?.presenter?.inlineAriaUnavailable(id) == true { return false }
        if attribute == .description { return accessibilityLabel() }
        return super.accessibilityAttributeValue(attribute)
    }
    override func accessibilityFrame() -> NSRect {
        guard let owner, let run = owner.presenter?.inlineText(id), let window = owner.window else { return .zero }
        let rect = owner.inlineRects(run).reduce(CGRect.null) { $0.union($1) }
        return rect.isNull ? .zero : window.convertToScreen(owner.convert(rect, to: nil))
    }
    /// An assistive app's press (VoiceOver's VO-Space, Switch Control) runs
    /// the run's `press` or `href` once AppKit's request has returned, as
    /// AppKit's own menu item runs its AXPress. AppKit answers the request
    /// with the first accessibility error recorded while it is open, and the
    /// update a press makes reads values back from views that lack them (a
    /// paragraph's `accessibilitySubrole()`): run inside it, a press that
    /// landed answered kAXErrorAttributeUnsupported.
    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? {
        owner?.appendingActions(to: nil, from: id, offeredBy: self)
    }
    override func accessibilityPerformPress() -> Bool {
        guard owner?.canActivateInline(id) == true else { return false }
        let incarnation = owner?.incarnation // a list may renew it for another item before then
        DispatchQueue.main.async { [weak owner, id] in if owner?.incarnation == incarnation { _ = owner?.activateInline(id) } }
        return true
    }
    // VoiceOver's show menu: the `contextmenu` of the run or the nearest run
    // or node above it, offered only where one answers (X84).
    override func accessibilityPerformShowMenu() -> Bool { owner?.inlineContextMenu(id) ?? false }
    override func isAccessibilitySelectorAllowed(_ selector: Selector) -> Bool {
        selector == #selector(accessibilityPerformShowMenu) ? owner?.inlineOffersContextMenu(id) == true : super.isAccessibilitySelectorAllowed(selector)
    }
}
#else
final class InlineAccessibility: UIAccessibilityElement, InspectionOwned {
    struct Key: Equatable {
        let name: String, language: String?, identifier: String?, href: String?, target: String?
        let traits: UIAccessibilityTraits, press: Bool
        init(owner: NodeView, run: InlineText, text: NSString, language: String?) {
            name = owner.inlineName(run, text: text); self.language = language
            identifier = run.props["testId"]; href = run.props["href"]; target = run.props["target"]
            press = run.handlers.contains("press")
            var flags: UIAccessibilityTraits = !(href ?? "").isEmpty || run.props["accessibilityRole"] == "link" ? .link : run.props["accessibilityRole"] == "button" ? .button : .staticText
            if owner.presenter?.inlineAriaUnavailable(run.id) == true { flags.insert(.notEnabled) }
            traits = flags
        }
    }
    @NodeRef var owner: NodeView?
    package let id: UInt32
    let key: Key
    var inspectionViewId: UInt32? { id }
    init(owner: NodeView, id: UInt32, key: Key) {
        _owner = NodeRef(wrappedValue: owner); self.id = id; self.key = key
        super.init(accessibilityContainer: owner)
        accessibilityIdentifier = key.identifier; accessibilityLanguage = key.language
        accessibilityLabel = key.name; accessibilityTraits = key.traits
    }
    override var accessibilityLabel: String? {
        get {
            guard let owner, let run = owner.presenter?.inlineText(id),
                  run.props["accessibilityLabelledBy"] != nil else { return super.accessibilityLabel }
            return owner.inlineName(run, text: owner.paragraphText as NSString)
        }
        set { super.accessibilityLabel = newValue }
    }
    override var accessibilityFrame: CGRect {
        get {
            guard let owner, let run = owner.presenter?.inlineText(id) else { return .zero }
            let rect = owner.inlineRects(run).reduce(CGRect.null) { $0.union($1) }
            return rect.isNull ? .zero : UIAccessibility.convertToScreenCoordinates(rect, in: owner)
        }
        set { }
    }
    override var accessibilityCustomActions: [UIAccessibilityCustomAction]? {
        get { owner?.appendingActions(to: super.accessibilityCustomActions, from: id, offeredBy: self) }
        set { super.accessibilityCustomActions = newValue }
    }
    override func accessibilityActivate() -> Bool {
        guard let owner else { return false }
        // The client may still hold this element after a run was removed or retargeted.
        _ = owner.textAccessibilityChildren()
        guard owner.extras?.textAX?.links[id] === self else { return false }
        return ExactSession.personAct(at: owner) { owner.activateInline(id) }
    }
    #if os(iOS)
    /// A draggable node's drag around its paragraph (D9)
    override var accessibilityDragSourceDescriptors: [UIAccessibilityLocationDescriptor]? {
        get { owner.flatMap { $0.presenter?.dragOut?.descriptors(of: $0, isElement: false) } }
        set { }
    }
    // Its node's drop point (DragInLink.swift)
    override var accessibilityDropPointDescriptors: [UIAccessibilityLocationDescriptor]? {
        get { owner.flatMap { $0.presenter?.dragIn?.dropPoints(of: $0) } }
        set { }
    }
    #endif
}

/// A paragraph's words beside its links, which UIKit makes no view for.
final class ParagraphAccessibility: UIAccessibilityElement, InspectionOwned {
    var inspectionViewId: UInt32? { owner?.id }
    override var accessibilityCustomActions: [UIAccessibilityCustomAction]? {
        get { owner?.appendingActions(to: super.accessibilityCustomActions, offeredBy: self) }
        set { super.accessibilityCustomActions = newValue }
    }
    @NodeRef var owner: NodeView?
    init(owner: NodeView) { _owner = NodeRef(wrappedValue: owner); super.init(accessibilityContainer: owner) }
    #if os(iOS)
    /// A draggable node's drag around the paragraph (D9)
    override var accessibilityDragSourceDescriptors: [UIAccessibilityLocationDescriptor]? {
        get { owner.flatMap { $0.presenter?.dragOut?.descriptors(of: $0, isElement: false) } }
        set { }
    }
    // Its node's drop point (DragInLink.swift)
    override var accessibilityDropPointDescriptors: [UIAccessibilityLocationDescriptor]? {
        get { owner.flatMap { $0.presenter?.dragIn?.dropPoints(of: $0) } }
        set { }
    }
    #endif
}
#endif
