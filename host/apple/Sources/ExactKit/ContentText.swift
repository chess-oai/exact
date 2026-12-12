// What a node's texts read as: the words a face draws and the words assistive
// technology is told, with accname's name from content and `aria-labelledby`.
#if os(macOS)
import AppKit
#else
import UIKit
#endif

private enum ContentReading {
    case drawn, spoken
    /// Every word of a subtree CSS or `aria-hidden` hides, which only an explicit
    /// reference to it asks for (`labelledBy`).
    case unshown
}

extension NodeView {
    /// The words a face draws from its texts: a run `visibility` hides is left out and an
    /// `aria-hidden` run, which is still painted, is kept. A `leftOut` child is left out, as in its name.
    package var drawnContent: String { drawnContent(staying: false) }

    package func drawnContent(staying: Bool) -> String {
        contentText(.drawn, staying: staying)
    }

    /// Its words as they are spoken: `drawnContent` without the runs `aria-hidden` takes out.
    package var spokenContent: String { contentText(.spoken) }

    /// Every word of this subtree, including text hidden by `visibility` or `aria-hidden`.
    package var unshownContent: String { contentText(.unshown) }

    /// Its name where a native control draws it as a title: `accessibleName` with `aria-hidden`
    /// runs kept. An authored label is the name as it is spoken.
    package var drawnName: String { drawnName(staying: false) }

    package func drawnName(staying: Bool) -> String {
        authoredLabel ?? contentText(.drawn, naming: true, staying: staying)
    }

    /// Its words as VoiceOver finds them: none `visibility` hides, no `aria-hidden` run, nothing under a node or run `excluding` names.
    package func exposedContent(naming: Bool, excluding: Set<UInt32> = []) -> String {
        contentText(.spoken, naming: naming, exposedOnly: true, excluding: excluding)
    }

    /// `naming`: accname's name from content (step 2F), in which a
    /// descendant's own label stands for its content, so a labelled image
    /// inside a link counts in the link's name, as on the web.
    private func contentText(_ reading: ContentReading, naming: Bool = false, exposedOnly: Bool = false,
                             excluding: Set<UInt32> = [], staying: Bool = false) -> String {
        if !exposedOnly || accessibilityExposed {
            // A Markdown or plain-atom text reads as the words it draws, with each
            // inline atom its accessible name (LLP 1045, LLP 1045.000 D8).
            if let text = props["text"], usesAtomMarkup, let plain = MarkdownLink.installed?.plain(text, range: nil, atoms: props["atoms"] ?? "", faces: props["atomFaces"] ?? "", plain: !isMarkdown, spoken: true) { return plain }
            if let text = props["text"] { return text }
            // A native button's children are its face, not views (LLP 1069.011 D5),
            // read from the kernel, current on its first batch (LLP 1069.011.000 D1).
            if isNativeButton {
                switch reading {
                case .drawn, .unshown: return face?.title ?? ""
                case .spoken: return face?.accessibleTitle ?? ""
                }
            }
            if isParagraph {
                switch reading {
                case .drawn: return drawnParagraphText
                case .spoken: return spokenParagraphText(excluding: excluding)
                case .unshown: return inlineText.lazy.filter(\.paints).map(\.readingText).joined()
                }
            }
        }
        // accname step 2A: a child that is not rendered, or is `aria-hidden`, names
        // nothing (habits F16: a tab's icon glyph). One the host hides still
        // names: a native control draws its words (a grouped list's sections,
        // a segmented control's tabs).
        let children = contentChildNodes(staying: staying)
        return children.compactMap { child in
            guard (reading == .unshown || !child.leftOut), !excluding.contains(child.id) else { return nil }
            let words: String
            if naming, !exposedOnly || child.accessibilityExposed, let label = child.authoredLabel {
                words = label
            } else {
                words = child.contentText(reading, naming: naming, exposedOnly: exposedOnly, excluding: excluding, staying: staying)
            }
            return words.isEmpty ? nil : words
        }.joined(separator: " ")
    }

    /// Children whose text belongs to this box, including grouped rows carried into
    /// collection cells and arrangement panes held in UIKit pane controllers.
    private func contentChildNodes(staying: Bool) -> [NodeView] {
        #if os(iOS) || os(tvOS)
        if let presenter {
            #if os(iOS)
            if #available(iOS 27.1, *), let panes = presenter.arrangements.authoredPanes(in: self) {
                return Self.committed(panes, reader: self)
            }
            #endif
            let carried = presenter.groupedLists?.carried(from: container) ?? []
            if !carried.isEmpty {
                let present = staying ? stayingChildNodes : childNodes
                let ids = presenter.chrome.childIDs(of: id)
                if ids.isEmpty { return Self.committed(present + carried, reader: self) }
                let available = Dictionary((present + carried).map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
                return Self.committed(ids.compactMap { available[$0] }, reader: self)
            }
        }
        #endif
        return staying ? stayingChildNodes : childNodes
    }

    /// Not rendered (`display: none`) or left out of the accessibility tree (`aria-hidden`).
    var leftOut: Bool { style["display"]?.string == "none" || props["accessibilityElementsHidden"] == "true" }
    /// HTML ID references split at the five ASCII whitespace bytes, even before a combining mark.
    package static func idRefs(_ names: String) -> [String] {
        names.utf8.split { $0 == 0x20 || $0 == 0x09 || $0 == 0x0a || $0 == 0x0c || $0 == 0x0d }
            .map { String(decoding: $0, as: UTF8.self) }
    }
    /// Its `aria-labelledby` text, else its `aria-label`, unless empty
    /// (accname: an empty label names nothing).
    package var authoredLabel: String? { labelledBy ?? props["accessibilityLabel"].flatMap { $0.isEmpty ? nil : $0 } }
    /// accname's step 2B (ledger2 Rough 3): the text of the elements
    /// `aria-labelledby` names, in order — each by its own label or content,
    /// never its own `aria-labelledby`, as accname does not recurse. An
    /// element that is itself hidden, or is inside a hidden one, still names:
    /// all its words are read, shown or not (step 2A's exception for a hidden
    /// node the relation references directly). Hidden by CSS or `aria-hidden`,
    /// never by a host that draws the element some other way.
    var labelledBy: String? { referencedLabel(props["accessibilityLabelledBy"]) }
    func referencedLabel(_ refs: String?) -> String? {
        guard let refs, let presenter else { return nil }
        let text = Self.idRefs(refs).compactMap { ref -> String? in
            guard let id = presenter.chrome.accessibilityID(ref), let named = presenter.textHost(id) else { return nil }
            let run = presenter.inlineText(id)
            if let label = (run?.props ?? named.props)["accessibilityLabel"], !label.isEmpty { return label }
            let hidden = sequence(first: named as PlatformView, next: \.superview).contains { ($0 as? NodeView)?.leftOut == true }
            if let run {
                let source = named.inlineText.lazy.filter(\.paints).map(\.text).joined() as NSString
                let unshown = hidden || !run.isVisibleForReading || presenter.inlineHiddenFromAccessibility(run)
                return named.spokenInlineText(in: run.range, source: source, unshown: unshown)
            }
            return named.contentText(hidden || named.cssVisibilityHidden ? .unshown : .spoken)
        }.filter { !$0.isEmpty }.joined(separator: " ")
        return text.isEmpty ? nil : text
    }
    package var accessibleName: String { authoredLabel ?? contentText(.spoken, naming: true) }
    /// Its accessible name read from the children that stay (`stayingChildNodes`), as a segment is named (`segmentFace`).
    package var segmentName: String { authoredLabel ?? contentText(.spoken, naming: true, staying: true) }
}
