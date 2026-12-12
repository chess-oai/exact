// @ref LLP 1021 D3 — which popovers an Apple host may present as the
// platform's own menu.

extension NodeView {
    private static let interactiveTextRoles: Set<String> = [
        "button", "link", "checkbox", "radio", "switch",
        "menuitem", "menuitemcheckbox", "menuitemradio",
    ]

    /// Whether this node carries `role="menu"`.
    var isMenuRole: Bool { props["accessibilityRole"] == "menu" }

    /// Whether this node is a plain non-interactive `text` row that may title
    /// a `role="menu"` popover when it appears first (LLP 1021 D3).
    var isMenuHeadingText: Bool {
        func plain(_ node: NodeView) -> Bool {
            guard node.kind == "text", !node.actsAsButton,
                  node.props["href"] == nil, !node.handlers.contains("press"),
                  node.props["popovertarget"] == nil, node.props["commandfor"] == nil,
                  node.props["contextPopover"] == nil
            else { return false }
            let interactiveInline = node.inlineText.contains { run in
                !(run.props["href"] ?? "").isEmpty || run.handlers.contains("press")
                    || run.props["popovertarget"] != nil || run.props["commandfor"] != nil
                    || run.props["contextPopover"] != nil
                    || Self.interactiveTextRoles.contains(run.props["accessibilityRole"] ?? "")
            }
            return !interactiveInline && node.renderedChildren.allSatisfy(plain)
        }
        return plain(self)
    }

    private var menuTextValue: String {
        guard isRenderedMenuContent else { return "" }
        let own = paragraphSpec().runs.map(\.text).joined()
        if !own.isEmpty || renderedChildren.isEmpty { return own }
        return renderedChildren.map(\.menuTextValue).filter { !$0.isEmpty }.joined(separator: " ")
    }

    private var menuRowLabel: String {
        let tag = props["semanticTag"] ?? kind
        if let testId = props["testId"], !testId.isEmpty { return "`\(tag)` (testId=\"\(testId)\")" }
        if let id = props["id"], !id.isEmpty { return "`\(tag)` #\(id)" }
        if kind == "text" {
            let words = menuTextValue.trimmingCharacters(in: .whitespacesAndNewlines)
            if !words.isEmpty {
                let shown = words.count > 40 ? String(words.prefix(40)) + "…" : words
                return "`text` \"\(shown)\""
            }
        }
        return "`\(tag)`"
    }

    /// A menu's leading title text (when `role="menu"` opens with a plain
    /// `text` row and excludes no child by `aria-labelledby`) and its rows.
    private var menuTitleParts: (leadingTitle: NodeView?, rows: [NodeView]) {
        let titles = (isMenuSection || isMenuRole) ? Set(Self.idRefs(props["accessibilityLabelledBy"] ?? "")) : []
        var excludedTitle = false
        let remaining = childNodes.filter { child in
            if child.props["contextPreview"] == "true" || child.props["popover"] != nil { return false }
            if !titles.isEmpty, titles.contains(child.props["id"] ?? "") { excludedTitle = true; return false }
            return true
        }
        if isMenuRole, !excludedTitle, let first = remaining.first, first.isMenuHeadingText {
            return (first, Array(remaining.dropFirst()))
        }
        return (nil, remaining)
    }

    /// The menu's heading (LLP 1021 D3): its leading plain `text` row's words
    /// when non-empty, else its authored label (`aria-labelledby` or
    /// `aria-label`); nil where it has neither.
    package var menuTitle: String? {
        if let heading = menuTitleParts.leadingTitle {
            let words = heading.menuTextValue
            if !words.isEmpty { return words }
        }
        return authoredLabel
    }

    /// Whether this popover is menu-shaped (LLP 1021 D3): `button` rows
    /// (a native one, one whose face fits a menu item, or text with at most
    /// one image), `hr` separators and `role="group"` sections of button
    /// rows, plus an optional leading plain `text` title on `role="menu"`, so
    /// it may present as the platform's menu (`NSMenu`, `UIMenu`). A popover
    /// inside it (a submenu authored in its parent) is no row of it: closed,
    /// it is `display: none` on the web.
    var menuShaped: Bool { menuShapeIssue == nil }

    /// Why this popover is not menu-shaped (LLP 1021 D3), naming the failing
    /// row; nil when it is menu-shaped.
    var menuShapeIssue: String? {
        let rows = menuRows
        func textOnly(_ node: NodeView) -> Bool {
            node.kind == "text" && node.renderedChildren.allSatisfy(textOnly)
        }
        func item(_ row: NodeView) -> Bool {
            guard row.isButton else { return false }
            if row.isNativeButton { return true }
            if let face = row.face, face.fits, !face.raster { return true }
            // Text, and at most one image: the item's title and its image.
            let content = row.renderedChildren
            let images = content.filter { $0.kind == "image" && $0.childNodes.isEmpty }
            return images.count <= 1 && content.allSatisfy { textOnly($0) || images.contains($0) }
        }
        for row in rows {
            if row.props["semanticTag"] == "hr" { continue }
            if row.isMenuSection {
                for inner in row.menuRows where !item(inner) {
                    if inner.props["semanticTag"] == "hr" {
                        return "an `hr` inside a `role=\"group\"` section (a section holds `button` rows only)"
                    }
                    if inner.isMenuSection {
                        return "a nested `role=\"group\"` inside a `role=\"group\"` section (a section holds `button` rows only)"
                    }
                    if inner.isButton {
                        return "\(inner.menuRowLabel) inside a `role=\"group\"` section has content a native menu item cannot show (only text and at most one image)"
                    }
                    return "\(inner.menuRowLabel) inside a `role=\"group\"` section is not a `button` row"
                }
                continue
            }
            if row.isButton {
                if !item(row) {
                    return "\(row.menuRowLabel) has content a native menu item cannot show (only text and at most one image)"
                }
                continue
            }
            if row.kind == "text", isMenuRole {
                return row.isMenuHeadingText
                    ? "\(row.menuRowLabel) is not a `button` row (only a single leading plain `text` titles a `role=\"menu\"`)"
                    : "\(row.menuRowLabel) is an interactive `text` row, not a plain heading or `button` row"
            }
            return "\(row.menuRowLabel) is not a `button`, `hr`, or `role=\"group\"` section"
        }
        if !rows.contains(where: { !$0.isMenuSection || !$0.menuRows.isEmpty }) {
            return "it has no menu rows"
        }
        return nil
    }

    /// A menu's rows: its children less a context menu's preview, a popover
    /// written inside it, any child its `aria-labelledby` names, and (on
    /// `role="menu"`) a leading plain `text` title.
    var menuRows: [NodeView] { menuTitleParts.rows }

    /// Its rows with each section's in its place.
    var menuRowsThroughSections: [NodeView] { menuRows.flatMap { $0.isMenuSection ? $0.menuRows : [$0] } }

    /// Whether this row of a menu is a section of rows (`role="group"`, as
    /// WAI-ARIA's menu pattern groups items), titled by its accessible name
    /// (LLP 1021 D3, amended 2026-11-12).
    var isMenuSection: Bool { !isButton && props["accessibilityRole"] == "group" }

    /// A section's title: the text its `aria-labelledby` names, else its
    /// `aria-label`; nil where it has neither.
    var menuSectionTitle: String? { authoredLabel }

    /// The children an item's title and subtitle are read from: those the
    /// page renders and exposes. An `aria-hidden` one (a submenu row's `›`,
    /// which the platform menu draws itself) is no part of the row's
    /// accessible name (LLP 1021 §5.2).
    var itemContent: [NodeView] { renderedChildren.filter { !$0.leftOut } }

    /// Whether the page renders this node as a row's content, as the
    /// kernel's face reads a custom button's children
    /// (`NodeRef::shows_in_face`): it is not `display: none`, and it is not
    /// a text or an image `visibility` hides inside its nearest enclosing
    /// button, or anywhere when it has none. A hidden box counts, since a
    /// descendant of it may be `visible` again. Under a button that is
    /// itself hidden the row is read whole, a child hidden by its own value
    /// included, which the kernel's face leaves out.
    var isRenderedMenuContent: Bool {
        guard style["display"]?.string != "none" else { return false }
        guard cssVisibilityHidden, kind == "text" || kind == "image" else { return true }
        let button = sequence(first: self as NodeView, next: \.nodeSuperview)
            .dropFirst().first(where: \.isButton)
        return button?.cssVisibilityHidden == true
    }

    /// The children the page renders (`isRenderedMenuContent`).
    var renderedChildren: [NodeView] { childNodes.filter(\.isRenderedMenuContent) }
}

extension MenuHost {
    /// Logs once per failing shape when a `role="menu"` popover that could
    /// present natively falls back to a painted popover (LLP 1021 D3).
    func noteMenuShape(_ pop: NodeView, noted: inout [UInt32: String]) {
        guard pop.isMenuRole, pop.platformMayDismiss, !pop.menuRows.isEmpty, let issue = pop.menuShapeIssue else {
            noted.removeValue(forKey: pop.id)
            return
        }
        let key = "\(pop.incarnation)|\(issue)"
        guard noted[pop.id] != key else { return }
        noted[pop.id] = key
        let name = pop.props["id"].map { "`\($0)`" } ?? "#\(pop.id)"
        presenter?.session?.log("menu \(name) paints as a popover instead of a native menu: \(issue)")
    }

    /// The title `row` takes from `face`, its own: the title the face shows,
    /// else a label, the text its `aria-labelledby` names before the face's
    /// (its `aria-label`), as its accessible name orders them (accname 1.2
    /// step 2B before 2D: https://www.w3.org/TR/accname-1.2/#computation-steps).
    func faceTitle(_ face: ButtonFace?, of row: NodeView) -> String? {
        face?.title ?? row.labelledBy ?? face?.label
    }

    /// The first image the page renders in or under `node`, in tree order.
    static func firstImage(in node: NodeView) -> NodeView? {
        for child in node.renderedChildren {
            if child.kind == "image" { return child }
            if let found = firstImage(in: child) { return found }
        }
        return nil
    }

    /// Whether a menu row's raster image carries `-exact-tint-color`
    /// (LLP 1011 §3), so the platform menu tints its alpha mask with the row's ink.
    static func isTemplateRaster(_ img: NodeView) -> Bool {
        img.style["tint_color"].map { $0 != .null } == true
    }

    /// A menu item shows a native button's face. In a custom row, two stacked
    /// texts supply its title and subtitle, even when the button is bare in
    /// place; a first text with no words leaves the row its one title.
    func label(of row: NodeView) -> (title: String, subtitle: String?) {
        if row.isNativeButton {
            let face = row.face
            return (faceTitle(face, of: row) ?? "", face?.subtitle)
        }
        let kids = row.itemContent
        let texts = kids.filter { $0.kind == "text" }, images = kids.filter { $0.kind == "image" }
        guard row.isButton, texts.count == 2, images.count <= 1, texts.count + images.count == kids.count,
              Self.stacks(row, texts) else { return (title(of: row), nil) }
        let first = title(of: texts[0]), second = title(of: texts[1])
        return first.isEmpty ? (title(of: row), nil) : (first, second.isEmpty ? nil : second)
    }

    /// The title of a custom button or a box: its content's, joined. A
    /// button whose content has none is titled by its authored label.
    func contentTitle(of v: NodeView) -> String {
        let content = v.itemContent
        // A custom button whose face fits is titled as a native one is: a
        // symbol-only row by its label (LLP 1069.011.000 D5). The face shows
        // an `aria-hidden` text, which an item's title leaves out (LLP 1021
        // §5.2), so a face with one does not stand.
        let hasAriaHiddenText = v.renderedChildren.contains { $0.kind == "text" && $0.props["accessibilityElementsHidden"] == "true" }
        if v.isButton, !hasAriaHiddenText, let face = v.face, face.fits, let title = faceTitle(face, of: v) { return title }
        let words = content.map(title(of:)).filter { !$0.isEmpty }.joined(separator: " ")
        return words.isEmpty && v.isButton ? v.authoredLabel ?? "" : words
    }

    /// Whether `row` lays `texts` one under the other, as its style says (a
    /// closed menu's rows are not laid out): block texts in a block box, or
    /// the texts of a flex column, whose face places its image at the `top`
    /// or `bottom` (the kernel's `press_face`). A text positioned out of the
    /// flow (a count at the row's corner) is in neither.
    private static func stacks(_ row: NodeView, _ texts: [NodeView]) -> Bool {
        guard texts.allSatisfy({ !["absolute", "fixed"].contains($0.layoutPosition) }) else { return false }
        switch row.style["display"]?.string ?? "block" {
        case "block": return texts.allSatisfy { ($0.style["display"]?.string ?? "block") == "block" }
        case "flex": return ["top", "bottom"].contains(row.face?.placement ?? "")
        default: return false
        }
    }
}
