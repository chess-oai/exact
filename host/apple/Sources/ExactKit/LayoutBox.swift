#if os(macOS)
import AppKit
#else
import UIKit
#endif

extension NodeView {
    /// Whether the view has a layout box: none under `display: none`, its own
    /// or an ancestor's, nor in a pane its native container hides, as
    /// `display: none` does. A scroller with none keeps its position; a
    /// picture with none is not decoded (LLP 1145 D5). An ancestor's display
    /// or parent changes every descendant's answer: the answer is kept until
    /// `scrollLayoutEpoch` moves.
    package var hasLayoutBox: Bool {
        #if os(iOS)
        // UIKit can hide an arranged pane without a batch or a reparenting.
        let cacheable: Bool
        if #available(iOS 27.1, *) {
            cacheable = presenter?.arrangements.entries.isEmpty != false
        } else { cacheable = true }
        #else
        let cacheable = true
        #endif
        if cacheable, scrollLayoutSeen == Self.scrollLayoutEpoch { return scrollLayoutBox }
        #if DEBUG
        Self.scrollLayoutWalksForTests += 1
        #endif
        scrollLayoutSeen = Self.scrollLayoutEpoch
        scrollLayoutBox = true
        var ancestor: MediaPlatformView? = self
        while let current = ancestor {
            if let node = current as? NodeView, node.style["display"]?.string == "none" || node.arrangementHidden {
                scrollLayoutBox = false; break
            }
            ancestor = current.superview
        }
        return scrollLayoutBox
    }
    /// Reconcile active `ScrollEnd` state after `display` changes: hiding aborts unfinished scrolling
    /// while preserving an already-queued end, and showing flushes an end that arrived while hidden.
    func syncScrollEndLayoutBoxes() {
        guard let presenter else { return }
        for id in presenter.scrollers {
            guard let node = presenter.views[id], let end = node.scrollEnd else { continue }
            if !node.hasLayoutBox {
                end.didLoseLayoutBox()
            } else if end.needsFlushAfterShow {
                end.clearFlushAfterShow()
                DispatchQueue.main.async { [weak node] in node?.endScroll() }
            }
        }
    }
    /// In a pane its native container hides (an iOS split's arrangement).
    private var arrangementHidden: Bool {
        #if !os(macOS)
        return presenter?.arrangementHides(self) == true
        #else
        return false
        #endif
    }
}
