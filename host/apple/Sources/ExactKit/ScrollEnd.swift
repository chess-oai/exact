import Foundation

/// Send one `scrollend` after the last move, once the gesture, momentum or animation ends.
final class ScrollEnd {
    /// How long an unbracketed move waits for the next one.
    static let quiet: TimeInterval = 0.1
    /// Depth of active layout-clamp passes whose offset adjustments update `seen` without arming `scrollend`.
    private static var clampDepth = 0
    /// Depth of explicit scroll passes inside `presenter.apply` (such as snap adjustments) that still arm `scrollend`.
    private static var scrollDepth = 0
    static var isClamping: Bool { clampDepth > 0 }
    static var isScrolling: Bool { scrollDepth > 0 }
    static func whileClamping<T>(_ body: () throws -> T) rethrows -> T {
        clampDepth += 1
        defer { clampDepth -= 1 }
        return try body()
    }
    static func whileScrolling<T>(_ body: () throws -> T) rethrows -> T {
        scrollDepth += 1
        defer { scrollDepth -= 1 }
        return try body()
    }

    private(set) var owed = false
    /// A queued completion survives hiding the scroll box. An unfinished gesture or animation does not.
    private(set) var queuedEnd = false
    /// Whether a queued `scrollend` callback arrived while the scroller had no layout box and waits to flush when shown.
    private(set) var needsFlushAfterShow = false
    /// Last offset, iOS inset and scale. Reports of unchanged geometry owe no event.
    private var seen: (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
    /// A live scroll (AppKit's gesture and momentum, or an agent drag) is running.
    var live = false
    var elementAnimation: UUID?
    private var settle: DispatchWorkItem?
    var hasPendingSettle: Bool { settle != nil }
    /// Whether this scroller has an animation or an owed/queued `scrollend` waiting to finish.
    var pendingCompletion: Bool {
        elementAnimation != nil || (!live && (settle != nil || (owed && queuedEnd)))
    }

    /// Record a layout-clamp offset change without arming `scrollend`.
    func sync(left: CGFloat, top: CGFloat, inset: CGFloat = 0, scale: CGFloat) {
        seen = (left, top, inset, scale)
    }

    /// Whether the scroller moved, so an end is now owed.
    func moved(left: CGFloat, top: CGFloat, inset: CGFloat = 0, scale: CGFloat) -> Bool {
        let at = (left, top, inset, scale)
        guard at != seen else { return false }
        seen = at
        owed = true
        queuedEnd = false
        needsFlushAfterShow = false
        return true
    }

    /// Replacing a check restarts the quiet period. A check must not capture its own work item.
    func settle(_ check: @escaping () -> Void) {
        settle?.cancel()
        queuedEnd = true
        needsFlushAfterShow = false
        let work = DispatchWorkItem { [weak self] in
            self?.settle = nil
            check()
        }
        settle = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.quiet, execute: work)
    }
    /// Mark that a bracketed scroll finished and queued its `scrollend` completion.
    func markQueuedEnd() {
        if owed { queuedEnd = true; needsFlushAfterShow = false }
    }
    /// Note that a queued end arrived while the scroller had no layout box, keeping `owed` unconsumed.
    func markDeferredWhileHidden() {
        settle?.cancel(); settle = nil
        if owed && queuedEnd { needsFlushAfterShow = true }
    }
    func clearFlushAfterShow() { needsFlushAfterShow = false }
    /// A gesture or animation whose end is reported holds the scroll.
    func hold() { settle?.cancel(); settle = nil; queuedEnd = false; needsFlushAfterShow = false }

    /// Abort unfinished scrolling on `display: none`. Keep an already-queued end.
    func didLoseLayoutBox() {
        guard live || elementAnimation != nil || !queuedEnd else { return }
        settle?.cancel(); settle = nil
        owed = false
        queuedEnd = false
        needsFlushAfterShow = false
        live = false
        elementAnimation = nil
    }

    /// Whether a `scrollend` is owed now; it is no longer.
    func take() -> Bool {
        settle?.cancel(); settle = nil
        queuedEnd = false
        needsFlushAfterShow = false
        defer { owed = false }
        return owed
    }
    /// Nothing owed or waiting: the view goes to another node or scroller.
    func reset() {
        settle?.cancel(); settle = nil
        owed = false; queuedEnd = false; needsFlushAfterShow = false
        live = false; elementAnimation = nil; seen = (0, 0, 0, 0)
    }
}
