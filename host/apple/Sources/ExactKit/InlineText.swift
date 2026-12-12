import ExactCore
import Foundation
import CoreText

extension InlineText {
    /// What it reads as: its text, or an image's `aria-label` (LLP 1011.002 D4).
    var readingText: String { lightRun.box == nil ? text : props["accessibilityLabel"] ?? "" }
    /// Whether it is shown: an image by its box, since an image's run is always `hidden`.
    var isVisibleForReading: Bool { lightRun.box == nil ? !hidden : boxShown }
    /// Whether a colour here is the view's tint (LLP 1095 D8).
    var namesTint: Bool {
        colorRef?.namesTint == true || backgroundRef?.namesTint == true || paint.namesTint || borderColors.contains { $0?.namesTint == true }
    }
    /// Whether resolved colour channels (`[r,g,b,a]` or wide 9-element) have non-zero alpha.
    private static func hasVisibleAlpha(_ c: [Double]) -> Bool {
        (c.count == 9 ? c[8] : c.count >= 4 ? c[3] : 0) > 0
    }
    /// The run in its paragraph owner's traits: `contrast` and `elevated`
    /// as `BatchValue.channels` takes them (LLP 1095 D5).
    func run(dark: Bool, contrast: Bool? = nil, elevated: Bool = false, tint: PlatformColor? = nil) -> Run {
        let opacity = self.opacity
        var value = lightRun
        if dark { value.color = darkColor; value.background = darkBackground }
        if let colorRef { value.color = colorRef.channels(dark: dark, contrast: contrast, elevated: elevated, tint: tint) }
        value.fixedInk = fixedInk
        if let backgroundRef { value.background = backgroundRef.channels(dark: dark, contrast: contrast, elevated: elevated, tint: tint) }
        if let bg = value.background, !Self.hasVisibleAlpha(bg) { value.background = nil }
        if value.border != nil {
            let current = value.color ?? SystemColor.canvasTextChannels(dark: dark, contrast: contrast)
            value.border?.colors = borderColors.map { $0?.channels(dark: dark, contrast: contrast, elevated: elevated, tint: tint) ?? current }
        }
        (value.shadow, value.stroke) = paint.resolve(dark: dark, contrast: contrast, elevated: elevated, tint: tint,
                                                     color: value.color ?? SystemColor.canvasTextChannels(dark: dark, contrast: contrast))
        if value.box == nil {
            let deco = paint.resolveDecoration(dark: dark, contrast: contrast, elevated: elevated, tint: tint,
                                               fontSize: value.size, boxId: id)
            value.decorationSpec.own = deco.own
            value.decorationSpec.underlineOffset = deco.underlineOffset
        }
        value.opacity = opacity < 1 ? [InlineOpacity(box: id, alpha: opacity)] : []
        value.backgroundOpacity = value.opacity
        return value
    }
    static func run(_ text: String, style: NodeStyle, href: String = "", dark: Bool, contrast: Bool? = nil, elevated: Bool = false,
                    tint: PlatformColor? = nil, boxId: UInt32 = 0) -> Run {
        var run = TextStyle.run(text, style: style)
        run.color = style["text_color"]?.textChannels(dark: dark, contrast: contrast, elevated: elevated, tint: tint)
        run.decoration = style["text_decoration_line"]?.string ?? ""
        run.href = href
        let paint = RunPaintRows(style)
        (run.shadow, run.stroke) = paint.resolve(dark: dark, contrast: contrast, elevated: elevated, tint: tint,
                                                 color: run.color ?? SystemColor.canvasTextChannels(dark: dark, contrast: contrast))
        let deco = paint.resolveDecoration(dark: dark, contrast: contrast, elevated: elevated, tint: tint,
                                           fontSize: run.size, boxId: boxId)
        run.decorationSpec.own = deco.own
        run.decorationSpec.underlineOffset = deco.underlineOffset
        run.hidden = (style["visibility"]?.string ?? "visible") != "visible"
        run.fixedInk = style["text_color"]?.fixesInk == true
        return run
    }
}

extension Run {
    /// Whether it is drawn underlined: written, or a link run with no
    /// decoration written where the platform underlines links. AppKit's
    /// `NSTextView.linkTextAttributes` does; UIKit's text links are the tint
    /// alone (LLP 1115 §3), so iOS invents none.
    var underlined: Bool {
        decoration.contains("underline") || (Run.linksUnderlined && decoration.isEmpty && !href.isEmpty)
    }
    #if os(macOS)
    static let linksUnderlined = true
    #else
    static let linksUnderlined = false
    #endif
}

extension Presenter {
    /// Values are located by logical id, but only their paragraph owns a view.
    func textHost(_ id: UInt32) -> NodeView? { views[id] ?? inlineOwners[id].flatMap { views[$0.owner] } ?? svgFocus.entry(for: id).flatMap { views[$0.owner] } }
    func inlineText(_ id: UInt32) -> InlineText? {
        guard let location = inlineOwners[id], let node = views[location.owner],
              node.inlineText.indices.contains(location.index) else { return nil }
        return node.inlineText[location.index]
    }
    /// Whether `aria-hidden` takes the run out, on it or on a run around it. A run `excluding` names is out the same way.
    func inlineHiddenFromAccessibility(_ run: InlineText, excluding: Set<UInt32> = []) -> Bool {
        var ancestor: InlineText? = run
        while let current = ancestor {
            if current.props["accessibilityElementsHidden"] == "true" || excluding.contains(current.id) { return true }
            ancestor = inlineText(current.parent)
        }
        return false
    }
    func inlineAriaUnavailable(_ id: UInt32) -> Bool {
        var current = inlineText(id)
        while let run = current {
            if let value = run.props["accessibilityDisabled"] { return value == "true" }
            current = inlineText(run.parent)
        }
        return textHost(id)?.ariaUnavailable == true
    }
    func inlineEnabled(_ id: UInt32) -> Bool {
        guard let host = textHost(id), !host.disabled,
              let value = inlineText(id), value.props["disabled"] != "true" else { return false }
        return !inlineInert(id)
    }
    func inlineInert(_ id: UInt32) -> Bool {
        guard let host = textHost(id), !host.inert, let value = inlineText(id) else { return true }
        var current: InlineText? = value
        while let run = current {
            if run.props["inert"] == "true" { return true }
            current = inlineText(run.parent)
        }
        return false
    }
    func forgetParagraph(_ node: NodeView) {
        for run in node.inlineText where inlineOwners[run.id]?.owner == node.id {
            inlineOwners.removeValue(forKey: run.id)
            if let name = run.props["id"] {
                chrome.inlineNamed[name]?.remove(run.id)
                if chrome.inlineNamed[name]?.isEmpty == true { chrome.inlineNamed[name] = nil }
                chrome.noteInlineNameChange(name)
            }
        }
        chrome.inlineActionOwners.remove(node.id)
        node.inlineText.removeAll()
        #if os(iOS)
        node.updateContextGestures()
        textSelection.remove(node) // its text interaction and selection go with it
        #endif
    }
    /// Whether `new` hides an inline run that was previously visible in `old`,
    /// so a kept raster holding its previous glyphs or box paint must retire at once.
    private static func hidesPreviouslyVisibleInlineRun(old: [InlineText], new: [InlineText]) -> Bool {
        guard !old.isEmpty, new.contains(where: { $0.hidden && $0.lightRun.box == nil }) else { return false }
        let wasVisible = Set(old.lazy.filter { !$0.hidden && $0.lightRun.box == nil }.map(\.id))
        return new.contains { $0.hidden && $0.lightRun.box == nil && wasVisible.contains($0.id) }
    }
    func applyParagraph(_ id: UInt32, _ runs: [InlineText]) {
        guard let node = views[id] else { return }
        #if os(macOS)
        let hadLinks = node.inlineText.contains(where: \.isLink)
        #endif
        let newlyHidden = Self.hidesPreviouslyVisibleInlineRun(old: node.inlineText, new: runs)
        forgetParagraph(node)
        var offset = 0
        if runs.contains(where: { $0.props["accessibilityActions"] != nil }) { chrome.inlineActionOwners.insert(id) }
        var rows = runs
        for i in rows.indices {
            let count = rows[i].paints ? rows[i].text.utf16.count : 0
            rows[i].range = NSRange(location: offset, length: count)
            offset += count
            inlineOwners[rows[i].id] = (id, i)
            if let name = rows[i].props["id"] {
                chrome.inlineNamed[name, default: []].insert(rows[i].id)
                chrome.noteInlineNameChange(name)
            }
        }
        // Container runs expose the union of their descendants, including nested links.
        for i in rows.indices.reversed() {
            if let parent = inlineOwners[rows[i].parent], parent.owner == id {
                rows[parent.index].range.length = max(NSMaxRange(rows[parent.index].range), NSMaxRange(rows[i].range)) - rows[parent.index].range.location
            }
        }
        node.inlineText = rows
        node.invalidateText()
        if node.cssVisibilityHidden || node.hidesAllParagraphText || newlyHidden { node.retireHiddenText() }
        node.updateInlineInteraction()
        node.updateTextAccessibility()
        #if os(iOS)
        node.updateContextGestures()
        #endif
        #if os(macOS)
        // Its `href` runs' pointing hand (`resetCursorRects`).
        if hadLinks || rows.contains(where: \.isLink) { noteCursorRects(node) }
        keyViewLoopStale = true
        if !node.inlineKeyViews.isEmpty { _ = node.syncInlineKeyViews() }
        #endif
    }
}

extension NodeView {
    /// Hit the same CoreText geometry as selection, rejecting blank space after a line.
    func textOffset(at point: CGPoint) -> Int? {
        #if os(macOS)
        if let readerParagraph { return readerParagraph.offset(at: point, node: self) }
        #endif
        // A fragmented paragraph's point, in its unfragmented box (LLP 1093 D8).
        let box = paragraphBox()
        let lines = columnRecord?.fragments.first(where: { $0.rect.contains(point) })?.lines
        guard let point = paragraphPoint(point), box.contains(point), let paragraph = paragraphLayout() else { return nil }
        let spec = paragraphSpec()
        guard let line = paragraph.lineIndex(at: CGPoint(x: point.x - box.minX, y: point.y - box.minY), align: spec.align, width: box.width) else { return nil }
        guard lines?.contains(line) != false else { return nil }
        let x = box.minX + paragraph.origin(line, align: spec.align, width: box.width)
        let width = CGFloat(CTLineGetTypographicBounds(paragraph.lines[line], nil, nil, nil))
        guard point.x >= x, point.x <= x + width else { return nil }
        let offset = paragraph.stringIndex(in: line, at: point.x - x)
        return offset == kCFNotFound ? nil : offset
    }
    /// Whether `run` can itself be hit by a pointer (`visibility: visible` and
    /// `pointer-events != none`).
    func isInlinePointerTarget(_ run: InlineText) -> Bool {
        guard !run.hidden else { return false }
        return run.pointerEvents ?? (style["pointer_events"]?.string != "none")
    }

    /// Whether `run` or any enclosing inline run below this paragraph carries hit slop.
    private func hasSloppedInlineAncestor(_ run: InlineText) -> Bool {
        var current: InlineText? = run
        while let item = current {
            if item.hasHitSlop { return true }
            current = presenter?.inlineText(item.parent)
        }
        return false
    }

    /// The eligible inline run directly under `point`'s shaped glyphs (index in `inlineText`).
    private func inlineUnderIndex(at point: CGPoint) -> Int? {
        // Runs' ranges address the source; the hit, the shaped text (LLP 1053 G5).
        guard let offset = textOffset(at: point).map({ sourceOffset($0) }) else { return nil }
        // Leaf lookup is logarithmic even in a paragraph with thousands of runs.
        var lo = 0, hi = inlineText.count
        while lo < hi {
            let mid = (lo + hi) / 2
            if inlineText[mid].range.location <= offset { lo = mid + 1 } else { hi = mid }
        }
        guard lo > 0 else { return nil }
        var index: Int? = lo - 1
        var innermost = true
        while let i = index {
            let current = inlineText[i]
            if NSLocationInRange(offset, current.range) {
                if innermost {
                    if current.hidden { return nil }
                    innermost = false
                }
                if isInlinePointerTarget(current),
                   !hasInlineHitSlop || inlineFragmentRects(current, clipToFragment: true).contains(where: { $0.contains(point) }) {
                    return i
                }
            }
            index = presenter?.inlineOwners[current.parent].flatMap { $0.owner == id ? $0.index : nil }
        }
        return nil
    }

    /// The inline run reached at `point`, stacking runs as the web and
    /// `PaintedInline::run_at` do: a run with `-exact-hit-slop` (and its
    /// descendants) lies in front of runs without, and within each group the
    /// later run in tree order (`inlineText` index) lies in front.
    func inlineTarget(at point: CGPoint, handler: String? = nil) -> InlineText? {
        guard !inlineText.isEmpty else { return nil }
        if clipsOwnOverflow && !ownBox.contains(point) { return nil }
        var slopIndex: Int?
        if hasInlineHitSlop {
            for i in inlineText.indices.reversed() {
                let run = inlineText[i]
                guard run.hasHitSlop, isInlinePointerTarget(run) else { continue }
                if inlineSlopRects(run).contains(where: { $0.contains(point) }) {
                    slopIndex = i
                    break
                }
            }
        }
        let underIndex = inlineUnderIndex(at: point)
        let winnerIndex: Int?
        switch (underIndex, slopIndex) {
        case (let under?, let slop?):
            winnerIndex = hasSloppedInlineAncestor(inlineText[under]) && under > slop ? under : slop
        case (let under?, nil):
            winnerIndex = under
        case (nil, let slop?):
            winnerIndex = slop
        case (nil, nil):
            winnerIndex = nil
        }
        guard let winnerIndex else { return nil }
        guard let handler else { return inlineText[winnerIndex] }
        var run: InlineText? = inlineText[winnerIndex]
        while let current = run {
            if current.handlers.contains(handler) { return current }
            run = presenter?.inlineText(current.parent)
        }
        return nil
    }
    func inlineLink(at point: CGPoint) -> String? { inlineLinkTarget(at: point)?.href }
    /// The link at `point`: its `href`, the `target` written with that `href` (a run's, or the
    /// text's own; a Markdown link has none), and whether a press may follow it, which it may
    /// not where the run pressed or the run that has the link is inert or disabled.
    func inlineLinkTarget(at point: CGPoint) -> (href: String, target: String?, enabled: Bool)? {
        let pressed = inlineTarget(at: point)
        var run = pressed
        while let pressed, let current = run {
            if let href = current.props["href"], !href.isEmpty {
                return (href, current.props["target"], [pressed, current].allSatisfy { presenter?.inlineEnabled($0.id) == true })
            }
            run = presenter?.inlineText(current.parent)
        }
        guard let offset = textOffset(at: point) else { return nil }
        var start = 0
        for run in paragraphSpec().runs {
            let end = start + run.text.utf16.count
            if offset >= start && offset < end {
                return run.href.isEmpty || run.hidden || Self.isPassiveReaderAtom(run.href) ? nil : (run.href, run.href == props["href"] ? props["target"] : nil, !disabled)
            }
            start = end
        }
        return nil
    }
    func inlineActivationTarget(at point: CGPoint) -> InlineText? { activationTarget(from: inlineTarget(at: point)) }
    /// The run a press on `run` acts on: it, or the nearest run it stands in, with a press or an `href`
    func activationTarget(from run: InlineText?) -> InlineText? {
        var run = run
        while let current = run {
            if current.handlers.contains("press") || !(current.props["href"] ?? "").isEmpty { return current }
            run = presenter?.inlineText(current.parent)
        }
        return nil
    }
    var linkDestination: String? { props["href"] ?? props["panelHref"] }

    package var defaultLink: String? {
        guard kind == "button", !handlers.contains("press"), let url = props["href"], !url.isEmpty else { return nil }
        return url
    }
    func activateLink(_ url: String, bubbled: Bool = false) -> Bool {
        if pressReaderAtom(url) { return true }
        guard let session = presenter?.session, !disabled, !(bubbled ? authoredInert : inert) else { return false }
        return session.follow(url, target: props["target"])
    }
    /// Whether `activateInline` acts on run `id`: it is enabled and has a
    /// `press`, or an `href` and a session to follow it. An assistive app's
    /// press answers with this and activates later (TextInteraction.swift).
    func canActivateInline(_ id: UInt32) -> Bool {
        guard let presenter, presenter.inlineEnabled(id), let run = presenter.inlineText(id) else { return false }
        return run.handlers.contains("press") || (presenter.session != nil && !(run.props["href"] ?? "").isEmpty)
    }
    /// `at`: the pointer's location in the window, or `nil` for keyboard / assistive activation (0, 0).
    func activateInline(_ id: UInt32, at: CGPoint? = nil, input: PressInput? = nil) -> Bool {
        guard canActivateInline(id), let presenter, let run = presenter.inlineText(id) else { return false }
        if run.handlers.contains("press") {
            #if os(iOS)
            if presenter.activationButton(from: self, inline: id) != nil {
                presenter.menus.activating(from: self, pressing: nil) { presenter.press(id, at: at, input: input) }
            } else { presenter.press(id, at: at, input: input) }
            #elseif os(macOS)
            presenter.menus.activating(from: self, pressing: nil, inline: id) { presenter.press(id, at: at, input: $0 ?? input) }
            #else
            presenter.press(id, at: at, input: input)
            #endif
            return true
        }
        // A route in the note navigates; anything else is the app's to open (session.follow).
        guard let url = run.props["href"], let session = presenter.session else { return false }
        return session.follow(url, target: run.props["target"])
    }
}
