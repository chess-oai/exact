// @ref LLP 1033: paint the same ordered inline runs the kernel measures.
import Foundation

/// Appearance and colour environment that `paragraphSpec()` resolved against,
/// so a spec cached before joining a window or across an appearance change
/// never outlives the traits it was built for.
struct TextSpecKey: Equatable {
    let dark: Bool
    let contrast: Bool
    let elevated: Bool
    let emphasized: Bool
    let theme: Int
    let system: Int
    let tint: [Double]?
}

extension NodeView {
    /// Resolve the computed tagged row after inheritance, using this node's font.
    package var usedLineHeight: CGFloat? {
        TextStyle.lineHeight(style["line_height"], size: number("font_size", PageFacts.defaultRootFontSize))
    }

    func textRun(_ value: String) -> Run {
        TextStyle.run(value, style: style, defaultSize: PageFacts.defaultRootFontSize)
    }

    package var isParagraph: Bool { kind == "text" }
    /// An `input` or a `textarea`: its overflow is its editor's, which scrolls
    /// its own text, as a web `<textarea>`'s inner editor does. A scroll view
    /// of the node's would lie over the editor and take its touches and clicks.
    var isTextControl: Bool { Self.isTextControl(kind) }
    static func isTextControl(_ kind: String) -> Bool { kind == "input" || kind == "textarea" }

    // A walk of the node tree says what it walks (LLP 1072 T13). A reader
    // (names, focus, the agent, derived reads of a header or a menu) walks the
    // committed tree: `childNodes`, `committed`, `committedSubviews`. A
    // walk that builds the tree (placement, the pixel grid, paint,
    // appearance) walks every box: `structuralChildren`, `structural`.
    // A subtree a batch has taken down and not yet removed (`Teardown`) is
    // held: in the window, outside the committed tree.

    /// Visits each node box among `views` that a reader of the committed tree
    /// finds without allocating an intermediate array.
    package static func forEachCommitted(_ views: [PlatformView], reader: NodeView? = nil, _ body: (NodeView) -> Void) {
        guard !views.isEmpty else { return }
        let insideHeld = reader?.held == true
        for view in views {
            if let node = view as? NodeView, insideHeld || !node.held { body(node) }
        }
    }
    /// The node boxes among `views` that a reader of the committed tree
    /// finds. `reader`, a box in a held subtree, finds its own subtree.
    package static func committed(_ views: [PlatformView], reader: NodeView? = nil) -> [NodeView] {
        guard !views.isEmpty else { return [] }
        var out: [NodeView] = []
        forEachCommitted(views, reader: reader) { out.append($0) }
        return out
    }
    /// Every node box among `views`, held or not.
    static func structural(_ views: [PlatformView]) -> [NodeView] { views.compactMap { $0 as? NodeView } }
    /// Whether `childNodes` can be non-empty without allocating a child array.
    package var mayHaveChildNodes: Bool {
        #if os(macOS)
        if props["semanticTag"] == "tr", presenter?.dataTables.children(of: self) != nil { return true }
        #endif
        return !container.subviews.isEmpty
    }
    /// Visits each child box a reader of this box finds without allocating an array.
    package func forEachChildNode(_ body: (NodeView) -> Void) {
        #if os(macOS)
        if props["semanticTag"] == "tr", let cells = presenter?.dataTables.children(of: self) {
            for cell in cells { body(cell) }
            return
        }
        #endif
        Self.forEachCommitted(container.subviews, reader: self, body)
    }
    /// The children a reader of this box finds (`committed`).
    package var childNodes: [NodeView] {
        #if os(macOS)
        if semanticTag == "tr", let cells = presenter?.dataTables.children(of: self) { return cells }
        #endif
        return Self.committed(container.subviews, reader: self)
    }
    /// Its children without those leaving, which keep their place for their exit but are no longer its own.
    package var stayingChildNodes: [NodeView] { childNodes.filter { presenter?.views[$0.id] === $0 } }
    /// Every child box, held or not (`structural`).
    var structuralChildren: [NodeView] { Self.structural(container.subviews) }

    /// The node box this view stands in: the nearest node view above it,
    /// past the containers and scroll views a box holds its children in.
    package var nodeSuperview: NodeView? {
        var at = superview
        while let v = at, !(v is NodeView) {
            #if os(macOS)
            if let cell = v as? DataTableCell { return cell.home }
            #endif
            at = v.superview
        }
        return at as? NodeView
    }

    /// The lines each box above this paragraph draws through its text and
    /// that box's stroke (colour, style, thickness, font size), nearest first
    /// (CSS Text Decoration 3 §2.1: a block container's lines reach its
    /// in-flow children's text). A box out of flow or an atomic one (a button,
    /// a control) takes none from the boxes above it, so the walk stops there.
    func decoratingAncestors(dark: Bool) -> [(String, DecorationStroke)] {
        var out: [(String, DecorationStroke)] = []
        var box: NodeView = self
        // A popover is out of flow too (the kernel's top layer), unless sticky.
        while !["absolute", "fixed"].contains(box.layoutPosition),
              box === self || !(box.actsAsButton || box.kind == "control"),
              let parent = box.nodeSuperview {
            if let lines = parent.style["text_decoration_line"]?.string, !lines.isEmpty, lines != "none" {
                var color = parent.textChannels("text_decoration_color", dark: dark)
                if color == nil {
                    var colored: NodeView? = parent
                    while let c = colored, c.style["text_color"] == nil { colored = c.nodeSuperview }
                    color = colored?.textChannels("text_color", dark: dark)
                }
                let rows = RunPaintRows(parent.style)
                let fontSize = CGFloat(parent.style["font_size"]?.number ?? 0)
                let stroke = DecorationStroke(style: rows.decorationStyle, color: color,
                                              thickness: rows.decorationThickness, fontSize: fontSize, boxId: parent.id)
                out.append((lines, stroke))
            }
            box = parent
        }
        return out
    }

    /// Whether an in-flow ancestor above `self` propagates a text decoration line.
    var hasDecoratedInFlowAncestor: Bool {
        guard presenter?.decoratedNodeCount ?? 1 > 0 else { return false }
        var box: NodeView = self
        while let parent = box.nodeSuperview {
            if let lines = parent.style["text_decoration_line"]?.string, !lines.isEmpty, lines != "none" { return true }
            if ["absolute", "fixed"].contains(parent.layoutPosition) { break }
            box = parent
        }
        return false
    }

    /// After a `popover` prop change that flips effective flow participation:
    /// invalidate affected paragraphs only when a decorated in-flow ancestor exists.
    func popoverFlowChanged(wasOutOfFlow: Bool) {
        let outOfFlow = ["absolute", "fixed"].contains(layoutPosition)
        guard outOfFlow != wasOutOfFlow, hasDecoratedInFlowAncestor else { return }
        invalidateFlowDecorations()
    }

    func invalidateFlowDecorations() {
        if isParagraph {
            invalidateText()
            #if os(macOS)
            needsDisplay = true
            #else
            setNeedsDisplay()
            #endif
            return
        }
        if field != nil || textArea != nil {
            refreshFieldDecorations()
            return
        }
        Self.visitParagraphs(in: subviews, fields: true) { node in
            if node.isParagraph {
                node.invalidateText()
                #if os(macOS)
                node.needsDisplay = true
                #else
                node.setNeedsDisplay()
                #endif
            } else {
                node.refreshFieldDecorations()
            }
        }
    }

    /// After a style change: where this box's lines, their colour/style/thickness,
    /// or whether it stands in flow changed, the paragraphs and fields it holds draw again.
    func decorationChanged(from old: NodeStyle) {
        let lines = style["text_decoration_line"], was = old["text_decoration_line"]
        let outOfFlow = ["absolute", "fixed"].contains(layoutPosition)
        let wasOutOfFlow = ["absolute", "fixed"].contains(Self.layoutPosition(old, popover: props["popover"] != nil))
        let positionFlipped = outOfFlow != wasOutOfFlow && hasDecoratedInFlowAncestor
        let paintChanged = lines != nil && (
            old["text_color"] != style["text_color"]
            || old["text_decoration_style"] != style["text_decoration_style"]
            || old["text_decoration_color"] != style["text_decoration_color"]
            || old["text_decoration_thickness"] != style["text_decoration_thickness"]
            || old["font_size"] != style["font_size"]
        )
        guard lines != was || paintChanged || positionFlipped else { return }
        if positionFlipped {
            if isParagraph {
                invalidateText()
                #if os(macOS)
                needsDisplay = true
                #else
                setNeedsDisplay()
                #endif
            } else if field != nil || textArea != nil {
                refreshFieldDecorations()
            }
        }
        Self.visitParagraphs(in: subviews, fields: true) { node in
            if node.isParagraph {
                node.invalidateText()
                #if os(macOS)
                node.needsDisplay = true
                #else
                node.setNeedsDisplay()
                #endif
            } else {
                node.refreshFieldDecorations()
            }
        }
    }
    /// Paragraphs (and optionally native fields) beneath native content holders as well as authored boxes.
    static func visitParagraphs(in roots: [PlatformView], fields: Bool = false, _ body: (NodeView) -> Void) {
        var stack = roots
        while let view = stack.popLast() {
            if let node = view as? NodeView,
               node.isParagraph || (fields && (node.field != nil || node.textArea != nil)) {
                body(node)
            }
            stack.append(contentsOf: view.subviews)
        }
    }
    var paragraphOwner: NodeView { self }

    package func paragraphLayout() -> Paragraph? {
        #if os(macOS)
        if readerParagraph != nil || presenter?.session?.regions.owns(self) == true { return nil }
        #endif
        // The kernel measures the CSS content box; borders and padding must
        // not become extra wrapping room when that paragraph is painted.
        let width = paragraphBox().width
        guard let engine = text else { return nil }
        if textLayoutValid, let cached = cachedTextLayout, cached.width == width, cached.namespace == engine.namespace {
            return cached.paragraph
        }
        let paragraph = engine.paragraph(paragraphSpec(), width: width, flow: flowShapes.map { $0.translated(CGPoint(x: -contentBox().minX, y: -contentBox().minY)) })
        if paragraph.flowIncomplete { presenter?.session?.log("wrap-flow: text #\(id) is incomplete and uses ordinary layout") }
        cachedTextLayout = (width, engine.namespace, paragraph)
        textLayoutValid = true
        engine.accepted(paragraph)
        return paragraph
    }

    /// Bumped whenever ancestor text decoration or document language changes invalidate plain-text `Spec` templates.
    static var textTemplateEpoch: UInt64 = 0

    // @ref LLP 1043.000 §3 D4 — invalidate this view, including cached layer ink.
    func applyFlow(_ wire: [[String: Any]]) {
        textStyleEpoch &+= 1
        // Worker surfaces encode ordinary lines only. Clear their key before
        // changing eligibility, including when an exclusion is removed.
        dropTextRaster()
        let wasEmpty = flowShapes.isEmpty
        flowShapes = wire.compactMap(TextFlowShape.init)
        if wasEmpty != flowShapes.isEmpty { cachedTextSpec = nil }
        cachedTextLayout = nil
        #if os(macOS)
        needsDisplay = true
        layer?.setNeedsDisplay()
        if hasInlineLinkCursorRects { presenter?.noteCursorRects(self) }
        #else
        setNeedsDisplay()
        layer.setNeedsDisplay()
        presenter?.noteOwedText(self)
        #endif
    }

    func invalidateText() {
        #if os(macOS)
        readerParagraph?.invalidatePaint()
        inlineAccessibility = nil
        #else
        if let presenter, presenter.applying { presenter.changedText.insert(id) }
        #endif
        cachedTextSpec = nil
        // Keep the previous accepted geometry alive through the next lookup.
        // A paint-only revision can reuse its ranges without breaking again.
        textLayoutValid = false
        // The old pixels stay up until the new ones replace them.
        textRasterKey = nil
        textRasterNamespace = nil
        #if os(macOS)
        textRasterPending = false
        presenter?.textWorkOwed.insert(id)
        if hasInlineLinkCursorRects { presenter?.noteCursorRects(self) }
        #else
        presenter?.requestTextPublication()
        #endif
    }

    /// Whether the raster was asked for in this node's engine's namespace:
    /// in another, its family indexes may name other faces.
    var textRasterNamespaceCurrent: Bool {
        textRasterNamespace != nil && textRasterNamespace == text?.namespace
    }

    /// CSS start/end resolve from direction, for paragraphs and native editors.
    var textAlignmentCode: Int {
        TextStyle.alignment(style)
    }
    /// The props a paragraph's spec reads (`paragraphSpec`): setting one
    /// invalidates what was laid out from the old value, whoever asked first.
    static let paragraphProps: Set<String> = ["text", "markup", "atoms", "atomFaces", "atomStyles", "href", "fitScale"]
    private func textNeedsTint() -> Bool {
        #if os(iOS) || os(tvOS)
        return usesTint
        #else
        if let cached = cachedNeedsTint { return cached }
        let needed = style.values.contains(where: \.namesTint) || inlineText.contains(where: \.namesTint)
        cachedNeedsTint = needed
        return needed
        #endif
    }

    private func currentTextSpecKey(night: Bool, contrast: Bool?, elevated: Bool, tint: PlatformColor?) -> TextSpecKey {
        #if os(macOS)
        let emphasized = inEmphasizedRow
        #else
        let emphasized = false
        #endif
        let effectiveContrast = contrast ?? SystemColor.highContrast
        let resolvedTint = tint.flatMap { SystemColor.channels("@tint", dark: night, contrast: effectiveContrast, elevated: elevated, tintColor: $0, fallback: nil) }
        return TextSpecKey(dark: night, contrast: effectiveContrast, elevated: elevated, emphasized: emphasized,
                           theme: ThemeRoles.generation, system: SystemColor.generation, tint: resolvedTint)
    }

    /// A paragraph whose spec was cached under another appearance, tint, theme
    /// or system-colour generation is invalidated and repainted — including a
    /// fixed-colour paragraph inheriting an ancestor's scheme-dependent
    /// decoration, and an off-window paragraph joining a window with a
    /// different appearance.
    func refreshTextForAppearance() {
        guard isParagraph, let cachedKey = cachedTextSpecKey else { return }
        #if os(iOS) || os(tvOS)
        let traits = traitCollection
        let night = traits.userInterfaceStyle == .dark
        let contrast: Bool? = switch traits.accessibilityContrast {
        case .high: true
        case .normal: false
        default: nil
        }
        #if os(iOS)
        let elevated = traits.userInterfaceLevel == .elevated
        #else
        let elevated = false
        #endif
        #else
        let night = drawsDark, contrast = drawsHighContrast, elevated = drawsElevated
        #endif
        let tint = textNeedsTint() ? viewTint : nil
        let key = currentTextSpecKey(night: night, contrast: contrast, elevated: elevated, tint: tint)
        guard cachedKey != key else { return }
        invalidateText()
        #if os(iOS) || os(tvOS)
        setNeedsDisplay()
        presenter?.requestTextPublication()
        #else
        needsDisplay = true
        #endif
    }

    package func paragraphSpec() -> Spec {
        // An inline run is not in the view hierarchy — its paragraph owns it
        // and it was removed from any superview — so it has no appearance of
        // its own to read. It inherits the paragraph's, which is the one
        // actually on screen. @ref LLP 1034 D2
        #if os(iOS) || os(tvOS)
        let traits = traitCollection
        let night = traits.userInterfaceStyle == .dark
        let contrast: Bool? = switch traits.accessibilityContrast {
        case .high: true
        case .normal: false
        default: nil
        }
        #if os(iOS)
        let elevated = traits.userInterfaceLevel == .elevated
        #else
        let elevated = false
        #endif
        #else
        let night = drawsDark, contrast = drawsHighContrast, elevated = drawsElevated
        #endif
        // The view's own tint, read once, where anything here names it (LLP 1095 D8).
        let tint = textNeedsTint() ? viewTint : nil
        #if os(iOS) || os(tvOS)
        if let tint, window != nil, paintExtras?.lastTintColor == nil {
            paintMore.lastTintColor = tint
            paintMore.lastTintMode = tintAdjustmentMode
        }
        #endif
        let specKey = currentTextSpecKey(night: night, contrast: contrast, elevated: elevated, tint: tint)
        if let spec = cachedTextSpec, cachedTextSpecKey == specKey { return spec }
        let plainText: String? = (!usesAtomMarkup && props["href"] == nil && props["fitScale"] == nil && flowShapes.isEmpty) ? props["text"] : nil
        if let value = plainText, let t = cachedSpecTemplate,
           t.epoch == textStyleEpoch, t.global == Self.textTemplateEpoch, t.key == specKey {
            var spec = t.spec
            spec.runs[0].text = value
            // Collapse white space as the cold path does (`TextStyle.spec`).
            if !spec.preserves { spec.source = SourceMap.collapse(&spec.runs, whiteSpace: spec.whiteSpace) }
            // Match `RunPaintRows.resolveDecoration`: default strokes keep `boxId == 0`
            // so equal labels share raster keys and paint identities across nodes.
            if spec.runs[0].decorationSpec.own != DecorationStroke() {
                spec.runs[0].decorationSpec.own.boxId = id
                spec.strut?.decorationSpec.own.boxId = id
            }
            assert(spec.strut?.decorationSpec.own == spec.runs[0].decorationSpec.own)
            cachedTextSpec = spec
            cachedTextSpecKey = specKey
            return spec
        }
        #if os(macOS)
        // In a table's selected row that AppKit draws emphasized, a role's ink is the selected item's (TableInkMac.swift).
        let outer = SystemColor.selectedItem
        SystemColor.selectedItem = inEmphasizedRow
        defer { SystemColor.selectedItem = outer }
        #endif
        var runs: [Run] = []
        let ink = textChannels("text_color", dark: night) ?? SystemColor.canvasTextChannels(dark: night, contrast: contrast)
        if usesAtomMarkup, let source = props["text"] {
            // Markdown or plain-atom source: the archive expands it into runs,
            // the same expansion the measurer used (LLP 1045 D3, LLP 1045.000).
            // Every piece is in the node's ink, or a share of it: one kind.
            var base = textRun("")
            base.fixedInk = style["text_color"]?.fixesInk == true
            let atoms = MarkdownAtoms(kinds: props["atoms"] ?? "", faces: props["atomFaces"] ?? "", styles: props["atomStyles"] ?? "", dark: night, contrast: contrast ?? SystemColor.highContrast,
                                      rtl: style["direction"]?.string == "rtl", plain: !isMarkdown)
            runs = MarkdownLink.installed?.expand(source, base: base, lineHeightRatio: isMarkdown ? style["line_height"]?.number : nil, color: textChannels("text_color", dark: night),
                                                  boldText: text?.boldTextSteps(base.family) == true, atoms: atoms) ?? [textRun(source)]
            if cssVisibilityHidden { for i in runs.indices { runs[i].hidden = true } }
            // `currentcolor` in a shadow or stroke is each piece's own colour.
            let rows = RunPaintRows(style), own = channels("text_color", dark: night) ?? SystemColor.canvasTextChannels(dark: night, contrast: contrast)
            for i in runs.indices {
                (runs[i].shadow, runs[i].stroke) = rows.resolve(dark: night, contrast: contrast, elevated: elevated, tint: tint, color: runs[i].color ?? own)
                runs[i].decorationSpec.underlineOffset = rows.underlineOffset
            }
        } else if let value = props["text"] {
            runs.append(InlineText.run(value, style: style, href: props["href"] ?? "", dark: night, contrast: contrast, elevated: elevated, tint: tint, boxId: id))
        } else {
            runs = inlineText.filter(\.paints).map { $0.run(dark: night, contrast: contrast, elevated: elevated, tint: tint) }
            let decorates = inlineText.contains(where: { !$0.paints && !$0.lightRun.decoration.isEmpty })
            let backs = inlineText.contains(where: {
                guard !$0.paints else { return false }
                let run = $0.run(dark: night, contrast: contrast, elevated: elevated, tint: tint)
                return run.background != nil || run.border != nil
            })
            let byId = Dictionary(inlineText.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
            for (i, leaf) in inlineText.filter(\.paints).enumerated() {
                runs[i].opacity = leaf.opacityGroups(in: byId)
                runs[i].backgroundOpacity = runs[i].opacity
            }
            // An inline container's lines reach its descendants' text, as the
            // paragraph's own do below, whatever the box's own visibility:
            // a hidden run paints neither its glyphs nor their lines.
            if decorates {
                for (i, leaf) in inlineText.filter(\.paints).enumerated() {
                    var up = byId[leaf.parent]
                    while let run = up {
                        up = byId[run.parent]
                        guard !run.lightRun.decoration.isEmpty else { continue }
                        let paint = run.run(dark: night, contrast: contrast, elevated: elevated, tint: tint)
                        var stroke = paint.decorationSpec.own
                        if stroke.color == nil { stroke.color = paint.color ?? ink }
                        stroke.fontSize = paint.size
                        stroke.boxId = run.id
                        runs[i].propagate(paint.decoration, stroke: stroke)
                    }
                }
            }
            // A container's background and border surround its descendants' fragments (CSS).
            if backs {
                // A leaf's nearest box with either is its own; each box around
                // it with one paints under it, every box its own fragments,
                // corners and padding (`OuterBackground`).
                for (i, leaf) in inlineText.filter(\.paints).enumerated() {
                    var up = byId[leaf.parent]
                    while let run = up {
                        up = byId[run.parent]
                        let paint = run.run(dark: night, contrast: contrast, elevated: elevated, tint: tint)
                        guard !paint.hidden, paint.background != nil || paint.border != nil else { continue }
                        if runs[i].background == nil && runs[i].border == nil {
                            (runs[i].background, runs[i].border) = (paint.background, paint.border)
                            (runs[i].backgroundBox, runs[i].backgroundRadii) = (paint.backgroundBox, paint.backgroundRadii)
                            (runs[i].backgroundBefore, runs[i].backgroundAfter) = (paint.backgroundBefore, paint.backgroundAfter)
                            (runs[i].backgroundAbove, runs[i].backgroundBelow) = (paint.backgroundAbove, paint.backgroundBelow)
                            runs[i].boxDecorationBreakClone = paint.boxDecorationBreakClone
                            runs[i].backgroundOpacity = run.opacityGroups(in: byId)
                        } else if paint.backgroundBox != 0 {
                            runs[i].outerBackgrounds.append(OuterBackground(color: paint.background ?? [0, 0, 0, 0], box: paint.backgroundBox,
                                                                            radii: paint.backgroundRadii,
                                                                            before: paint.backgroundBefore, after: paint.backgroundAfter,
                                                                            above: paint.backgroundAbove, below: paint.backgroundBelow,
                                                                            border: paint.border, opacity: run.opacityGroups(in: byId),
                                                                            clone: paint.boxDecorationBreakClone))
                        }
                    }
                }
            }
            // A box's identity is paint only where a box is rounded: square
            // backgrounds keep sharing what they share (TextPaint's keys).
            // So is one that reaches past its text (its padding), or stands in
            // another's, or beside a box's room, which no background covers
            // but its own boxes', or has a border, sliced at its ends.
            if !runs.contains(where: { $0.border != nil || $0.boxDecorationBreakClone || !$0.outerBackgrounds.isEmpty || $0.background != nil && ($0.backgroundRadii.contains { !$0.isZero } || $0.backgroundBefore != 0 || $0.backgroundAfter != 0
                                                                   || $0.backgroundAbove != 0 || $0.backgroundBelow != 0) })
                && !runs.contains(where: { $0.inlineStart != 0 || $0.inlineEnd != 0 || !$0.cloneEdges.isEmpty }) {
                for i in runs.indices { runs[i].backgroundBox = 0; runs[i].backgroundRadii = []; runs[i].outerBackgrounds = [] }
            }
        }
        // The paragraph's own lines reach every run its children paint
        // (CSS Text Decoration 3 §2.1); its own text's run already has them.
        if props["text"] == nil || usesAtomMarkup, let lines = style["text_decoration_line"]?.string, !lines.isEmpty, lines != "none" {
            let paint = RunPaintRows(style)
            var stroke = paint.resolveDecoration(dark: night, contrast: contrast, elevated: elevated, tint: tint,
                                                 fontSize: CGFloat(style["font_size"]?.number ?? 16), boxId: id).own
            if stroke.color == nil { stroke.color = ink }
            for i in runs.indices { runs[i].propagate(lines, stroke: stroke) }
        }
        var strut: Run
        if props["text"] != nil && !usesAtomMarkup, var base = runs.first {
            base.text = ""
            strut = base
        } else {
            strut = InlineText.run("", style: style, href: props["href"] ?? "", dark: night,
                                   contrast: contrast, elevated: elevated, tint: tint, boxId: id)
        }
        // So do the lines of the boxes it stands in, each in that box's stroke.
        let ancestors = decoratingAncestors(dark: night)
        for (lines, raw) in ancestors {
            var stroke = raw
            if stroke.color == nil { stroke.color = ink }
            for i in runs.indices { runs[i].propagate(lines, stroke: stroke) }
            strut.propagate(lines, stroke: stroke)
        }
        var spec = TextStyle.spec(runs: runs, style: style, props: props, strut: strut,
                                  color: ink,
                                  language: paragraphLanguage, flow: !flowShapes.isEmpty) { runs in
            guard usesAtomMarkup, let text else { return runs }
            return MarkdownLink.installed?.atomIcons(text, runs, node: self) ?? runs
        }
        spec.gatherShadows()
        cachedTextSpec = spec
        cachedTextSpecKey = specKey
        if plainText != nil, ancestors.isEmpty, !spec.automaticHyphens,
           spec.runs.count == 1, spec.shadow == nil, spec.runs[0].shadow == nil {
            var template = spec
            template.runs[0].text = ""
            template.source = SourceMap()
            cachedSpecTemplate = (template, specKey, textStyleEpoch, Self.textTemplateEpoch)
        }
        return spec
    }

    /// Grouped shaped-to-source atom spans for a plain `text` node with `atoms`
    /// (adjacent icon and label runs share one raw source range).
    private func plainAtomSpans(_ spec: Spec) -> [(shapedStart: Int, shapedEnd: Int, rawStart: Int, rawEnd: Int)] {
        var out: [(Int, Int, Int, Int)] = []
        var shaped = 0
        for run in spec.runs {
            let len = (run.text as NSString).length
            defer { shaped += len }
            guard let range = Self.readerAtom(run.href)?.range else { continue }
            let (r0, r1) = (range.location, NSMaxRange(range))
            if let last = out.last, last.2 == r0, last.3 == r1, last.1 == shaped {
                out[out.count - 1].1 = shaped + len
            } else {
                out.append((shaped, shaped + len, r0, r1))
            }
        }
        return out
    }

    /// A shaped-text offset in the node's source text, and back (LLP 1053 G5,
    /// LLP 1045.000). On a plain `text` node with `atoms`, pills count in UTF-16
    /// source units; an offset inside a pill snaps to its start (`end == false`)
    /// or end (`end == true`).
    package func sourceOffset(_ shaped: Int, end: Bool = false) -> Int {
        let spec = paragraphSpec()
        guard hasPlainAtoms, let raw = props["text"] else { return spec.source.source(shaped) }
        let spans = plainAtomSpans(spec)
        guard !spans.isEmpty else { return spec.source.source(shaped) }
        let rawLen = (raw as NSString).length
        var preDelta = 0
        for span in spans {
            if shaped <= span.shapedStart {
                return min(spec.source.source(shaped) + preDelta, span.rawStart)
            }
            if shaped < span.shapedEnd { return end ? span.rawEnd : span.rawStart }
            let hyphens = spec.source.inserted.filter { $0 >= span.shapedStart && $0 < span.shapedEnd }.count
            preDelta += (span.rawEnd - span.rawStart) - ((span.shapedEnd - span.shapedStart) - hyphens)
            if shaped == span.shapedEnd { return span.rawEnd }
        }
        return min(spec.source.source(shaped) + preDelta, rawLen)
    }

    package func shapedOffset(_ source: Int, end: Bool = false) -> Int {
        let spec = paragraphSpec()
        guard hasPlainAtoms else { return spec.source.collapsed(source) }
        let spans = plainAtomSpans(spec)
        guard !spans.isEmpty else { return spec.source.collapsed(source) }
        let totalShaped = spec.runs.reduce(0) { $0 + ($1.text as NSString).length }
        var preDelta = 0
        for span in spans {
            if source <= span.rawStart {
                return min(spec.source.collapsed(source - preDelta), span.shapedStart)
            }
            if source < span.rawEnd { return end ? span.shapedEnd : span.shapedStart }
            let hyphens = spec.source.inserted.filter { $0 >= span.shapedStart && $0 < span.shapedEnd }.count
            preDelta += (span.rawEnd - span.rawStart) - ((span.shapedEnd - span.shapedStart) - hyphens)
            if source == span.rawEnd { return span.shapedEnd }
        }
        return min(spec.source.collapsed(source - preDelta), totalShaped)
    }
}

extension Presenter {
    /// A paragraph's lines are broken, shaped and painted in its engine's
    /// identity namespace (`TextNamespace`). A new font catalog, text
    /// preference, line scale or engine can move them with no change to the
    /// paragraph, so in a new namespace every paragraph is drawn again, as a
    /// change to its text draws it (`Presenter.touched`): the pixels shown
    /// follow the layout a tap reads (`paragraphLayout`). Each batch asks at
    /// its start, before it makes any paragraph, so a session's first batch
    /// has none to draw again. Each text pass asks as well, for a change no
    /// batch follows.
    func reconcileTextNamespace() {
        let namespace = session?.text.namespace
        guard namespace != textNamespace else { return }
        textNamespace = namespace
        #if os(macOS)
        textWorkNeedsScan = true
        #else
        textRasters.invalidatePreraster()
        #endif
        func drawAgain(_ node: NodeView) {
            guard node.isParagraph else { return }
            node.invalidateText()
            #if os(macOS)
            node.needsDisplay = true
            #else
            node.setNeedsDisplay()
            // Where it shows, painted in this frame (`paintChangedText`).
            changedText.insert(node.id)
            #endif
            // A filtered box's picture and a canvas's capture hold its old pixels.
            if let boxFilters, !boxFilters.isEmpty { boxFilters.changed(node) }
            node.repaintThrough()
        }
        for node in views.values { drawAgain(node) }
        #if !os(macOS)
        if !applying { paintChangedText() }
        #endif
    }
}

extension PlatformView {
    /// `subviews` less the held node boxes, unless this view is in a held
    /// subtree itself: a reader's descent (`NodeView.committed`).
    var committedSubviews: [PlatformView] {
        if (self as? NodeView)?.held == true { return subviews }
        return subviews.filter { ($0 as? NodeView)?.held != true }
    }
}
