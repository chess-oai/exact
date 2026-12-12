// CSS `visibility` (inherited). `hidden` and `collapse` keep the box and
// turn off its own painting, hit-testing and accessibility. A descendant that
// computes `visible` still paints and is hit. `display: none` is `isHidden`
// and removes the subtree; this does not.
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Computed visibility hides the box unless it is `visible`, the initial value.
package func cssVisibilityHides(_ style: NodeStyle) -> Bool {
    (style["visibility"]?.string ?? "visible") != "visible"
}

extension NodeView {
    package var cssVisibilityHidden: Bool { cssVisibilityHides(style) }

    /// A hidden paragraph that still has an inline run painting visible ink.
    /// A paragraph that is not hidden answers false without walking its runs,
    /// so a visible paragraph's raster decision does not scan them.
    var paintsVisibleInlineRun: Bool {
        guard cssVisibilityHidden else { return false }
        return inlineText.contains { $0.paints && !$0.run(dark: drawsDark).hidden }
    }

    /// A hidden paragraph that still exposes a visible inline run or inline
    /// image box (`InlineText.isVisibleForReading`, which reads `boxShown` for
    /// an inline image whose placeholder run is always `hidden`).
    var exposesVisibleInlineRun: Bool {
        guard cssVisibilityHidden else { return false }
        return inlineText.contains { $0.paints && $0.isVisibleForReading }
    }

    /// Whether this paragraph paints text of its own (visible, or holding a
    /// visible painted inline run). Unlike `accessibilityExposed`, excludes a
    /// hidden paragraph whose only visible inline content is an image box.
    package var paintsParagraph: Bool { !cssVisibilityHidden || paintsVisibleInlineRun }

    /// Whether this paragraph paints no text or inline box of its own: either
    /// its own visibility hides it with no visible inline run, or every inline
    /// run it holds computes `visibility: hidden` or `collapse`.
    var hidesAllParagraphText: Bool {
        if cssVisibilityHidden { return !paintsVisibleInlineRun }
        guard props["text"] == nil, !inlineText.isEmpty else { return false }
        return !inlineText.contains { !$0.hidden && ($0.paints || $0.lightRun.background != nil || $0.backgroundRef != nil || $0.lightRun.border != nil) }
    }

    /// In the accessibility tree when this element paints, or when a run or
    /// inline image inside a hidden paragraph still computes `visible` (the web
    /// keeps that span or image).
    package var accessibilityExposed: Bool { !cssVisibilityHidden || exposesVisibleInlineRun }

    /// CSS `visibility` hides this node and all it holds (CSS 2.2 §11.2).
    /// A native button's face is part of its control and hides with it.
    package var hiddenWhole: Bool {
        guard !accessibilityExposed else { return false }
        guard !isNativeButton, let presenter else { return true }
        #if os(iOS) || os(tvOS)
        let children = presenter.flats.children(of: id) ?? childNodes.map(\.id)
        #else
        let children = childNodes.map(\.id)
        #endif
        return children.allSatisfy { id in
            if let child = presenter.views[id] {
                return child.style["display"]?.string == "none" || child.props["popover"] != nil
                    || child.semanticTag == "dialog" || child.hiddenWhole
            }
            #if os(iOS) || os(tvOS)
            if let style = presenter.flats.leaves[id]?.style {
                return style["display"]?.string == "none" || cssVisibilityHides(style)
            }
            #endif
            return true
        }
    }

    /// This node's own platform content. Child node views keep their own
    /// computed visibility, and so does a scroll or clip that holds them.
    func applyCssVisibility() {
        let hidden = cssVisibilityHidden
        if hidden { giveUpFocus() }
        #if os(macOS)
        if hidden, field?.currentEditor() != nil || textArea.map({ $0.window?.firstResponder === $0 }) == true {
            DispatchQueue.main.async { [weak self] in
                guard let self, self.cssVisibilityHidden else { return }
                self.hideEditors(true)
            }
        } else { hideEditors(hidden) }
        syncMaterialVisibility()
        applyBackdrop()
        #else
        field?.isHidden = hidden
        textArea?.isHidden = hidden
        if hidden { materialView?.effect = nil }
        else if materialView != nil, materialView?.effect == nil { updateMaterial() }
        #endif
        presenter?.boxAnimations.boxVisibility(id, hidden: hidden, clock: presenter?.session?.clock)
        symbolView?.isHidden = hidden
        #if os(iOS) || os(tvOS)
        symbolLayer?.isHidden = hidden
        #endif
        web?.isHidden = hidden
        metal?.isHidden = hidden
        video?.applyCssHidden(hidden)
        presenter?.controls.controls[id]?.isHidden = hidden
        #if os(macOS)
        symbolClip?.isHidden = hidden
        symbolShape?.isHidden = hidden
        #endif
        guard isParagraph else { return }
        // The bitmap `invalidateText` left up. A fully hidden paragraph may
        // raster blank afterwards; a visible run draws through TextEngine.
        if hidden { retireHiddenText() }
        if hidden || inlineText.contains(where: { $0.paints && $0.run(dark: drawsDark).hidden }) { updateTextAccessibility() }
    }

    #if os(macOS)
    private func hideEditors(_ hidden: Bool) {
        field?.isHidden = hidden
        textArea?.isHidden = hidden
        textAreaScroll?.isHidden = hidden
    }
    #endif

    /// A box hidden now no longer holds the focus it had: no ring, no keys
    /// (its own, or its field's or text area's editor). On the next turn:
    /// ending an edit sends its `change` at once, which must not apply a batch
    /// inside the one applying this style.
    func giveUpFocus() {
        DispatchQueue.main.async { [weak self] in
            guard let self, self.cssVisibilityHidden else { return }
            #if os(macOS)
            guard let window = self.window, window.firstResponder === self || window.firstResponder === self.textArea
                || self.field?.currentEditor() != nil else { return }
            window.makeFirstResponder(nil)
            #else
            for responder in [self, self.field, self.textArea].compactMap({ $0 }) where responder.isFirstResponder {
                _ = responder.resignFirstResponder()
            }
            #if os(tvOS)
            if self.isFocused { self.setNeedsFocusUpdate(); self.updateFocusIfNeeded() } // the remote's focus moves on
            #endif
            #endif
        }
    }

    /// Take down the text bitmap this paragraph was already showing.
    /// `dropTextRaster` clears the layer only while the paragraph still
    /// rasters. A visible run makes it stop, and the old surface would stay.
    func retireHiddenText() {
        dropTextRaster()
        #if os(macOS)
        readerParagraph?.retireHiddenPixels()
        layer?.contents = nil
        needsDisplay = true
        #else
        setNeedsDisplay()
        #endif
    }

    /// Whether an eligible inline run (visible, `pointer-events != none`)
    /// covers `point` in this paragraph (glyphs or hit slop).
    func inlineRunShows(at point: CGPoint) -> Bool {
        isParagraph && inlineTarget(at: point) != nil
    }

    #if os(macOS)
    /// `pointer-events: none`, this box's own hit while it is `visibility: hidden` or `collapse`,
    /// or a click in a cover-only strip that holds reached descendants alone (LLP 1123 D13). A
    /// descendant node, and an eligible inline run, are not refused.
    func refusesOwnHit(_ hit: NSView, local: CGPoint) -> Bool {
        let events = style["pointer_events"]?.string == "none"
        let outsideOwn = hasCoverPastOwn && !ownBox.contains(local)
            && !(scroll.map { hit.isDescendant(of: $0) } ?? false)
        guard events || cssVisibilityHidden || outsideOwn else { return false }
        var owner: NSView? = hit
        while let view = owner, !(view is NodeView) { owner = view.superview }
        guard owner === self else { return false }
        if !outsideOwn, (kind == "svg" && presenter?.svg?.hits(id, at: local) == true) || inlineRunShows(at: local) { return false }
        return true
    }
    #endif
}
