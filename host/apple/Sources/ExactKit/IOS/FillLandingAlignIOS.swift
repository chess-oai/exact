// Landing for late-arriving async list fills while UIKit scrolls (#3285, LLP 1072 §3.2): a fill that arrives more
// than a third of a frame past the frame's start, while UIKit scrolls one of the session's scrollers in its UI
// updates, waits for the start of the next frame, unless an uncovered gap, a synchronous read or input, or the
// scroll's end requires it at once.
#if os(iOS) || os(tvOS)
import UIKit
import QuartzCore

final class FillLandingAligner {
    /// What `FrameClock.shared` knows the aligner by
    private final class Token {}
    private let token = Token()
    /// The `UIUpdateLink` on the session's viewport, whose next update lands the parked fill (iOS and tvOS 18)
    private var updateLink: AnyObject?
    /// How many fills have parked, by which a wait's bound knows its own park
    private var parks = 0

    #if DEBUG
    var enabled = true
    var deferredCountForTests = 0
    var alignedLandCountForTests = 0
    var immediateLandCountForTests = 0
    /// Optional test override for active-scroll state when UIKit touch state is not driven.
    var scrollingOverrideForTests: Bool?
    /// Optional test override for the frame duration (e.g. `1.0 / 120.0`).
    var frameDurationOverrideForTests: TimeInterval?
    /// Tests run the schedule of iOS and tvOS 17, which have no `UIUpdateLink`, on a newer system.
    var usesAppClock = false
    /// Optional test override for how long a parked fill waits for a frame (`waitBound`)
    var waitBoundOverrideForTests: TimeInterval?
    /// Whether the parked fill waits on the app's clock, which runs a display link
    var asksAppClockForTests: Bool { FrameClock.shared.wants(token) }
    /// Whether a parked fill waits for the next frame
    var isArmedForTests: Bool {
        if #available(iOS 18, tvOS 18, *), (updateLink as? UIUpdateLink)?.isEnabled == true { return true }
        return asksAppClockForTests
    }

    func resetStatsForTests() {
        deferredCountForTests = 0
        alignedLandCountForTests = 0
        immediateLandCountForTests = 0
    }
    #else
    private let usesAppClock = false
    #endif

    /// Waits for the start of the next frame to land the parked fill. A fill parks while UIKit scrolls a scroller in
    /// its UI updates, one every frame (`UIScrollView.scrollsInUpdates`), so on iOS and tvOS 18 a
    /// [`UIUpdateLink`](https://developer.apple.com/documentation/uikit/uiupdatelink) that asks for no update hears
    /// the next one and lands the fill before the update dispatches its events. iOS and tvOS 17 have no update
    /// link: the app's clock lands the fill first in its next tick.
    ///
    /// The wait is bounded, because a parked fill holds the session's timers, frame tasks and replies
    /// (`fillInFlight`) and the frame may not come: a hidden window, or a viewport that left its window, gets no
    /// update, and none is measured on a phone under a finger that holds a drag still. When two frames' time
    /// brings no frame, nothing scrolls for the landing to delay, and the fill lands in a main-queue turn.
    func arm(session: ExactSession) {
        if #available(iOS 18, tvOS 18, *), !usesAppClock {
            link(for: session).isEnabled = true
        } else {
            FrameClock.shared.want(token, .fillAlign, rate: .default) { [weak self, weak session] _ in self?.land(session) }
        }
        parks &+= 1
        let park = parks
        DispatchQueue.main.asyncAfter(deadline: .now() + waitBound(for: session)) { [weak self, weak session] in
            // Leave a later park to its own bound. A park that has landed left nothing parked, and the flush does nothing.
            guard let self, parks == park else { return }
            session?.flushDeferredFillLanding()
        }
    }

    private func waitBound(for session: ExactSession) -> TimeInterval {
        #if DEBUG
        if let bound = waitBoundOverrideForTests { return bound }
        #endif
        return 2 * session.presenter.scrollPump.currentFrameDuration
    }

    func disarm() {
        if #available(iOS 18, tvOS 18, *) { (updateLink as? UIUpdateLink)?.isEnabled = false }
        FrameClock.shared.drop(token)
    }

    private func land(_ session: ExactSession?) {
        disarm()
        guard let session, session.published.takeDeferred() else { return }
        #if DEBUG
        alignedLandCountForTests += 1
        #endif
        session.landPublished(aligned: true)
    }

    @available(iOS 18, tvOS 18, *)
    private func link(for session: ExactSession) -> UIUpdateLink {
        if let link = updateLink as? UIUpdateLink { return link }
        let link = UIUpdateLink(view: session.presenter.viewport)
        link.addAction(to: .beforeEventDispatch) { [weak self, weak session] _, _ in self?.land(session) }
        updateLink = link
        return link
    }

    deinit {
        if Thread.isMainThread { disarm() }
    }
}

extension ExactSession {
    /// Whether the head publication is a late-arriving async list fill, while UIKit scrolls, that waits for the
    /// start of the next frame.
    func shouldDeferLateFill() -> Bool {
        guard ExactSession.asyncFills,
              clock == nil,
              state != .destroyed,
              !drainingForQuit,
              !landing,
              !applying,
              pending.isEmpty else { return false }
        #if DEBUG
        guard published.aligner.enabled else { return false }
        #endif
        guard let head = published.peek(),
              case .fill(let view) = head.kind,
              !published.hasNonFill else { return false }
        // Never delay an uncovered viewport gap or glimpse rescue.
        guard presenter.collections.covers(view),
              !presenter.collections.glimpses.contains(view) else { return false }
        // Park only where a next frame is expected: UIKit scrolls a scroller in its UI updates, one every frame,
        // and the viewport is in a window, whose updates the aligner hears
        let pump = presenter.scrollPump
        #if DEBUG
        let scrolling = published.aligner.scrollingOverrideForTests ?? pump.scrollsInUpdates
        #else
        let scrolling = pump.scrollsInUpdates
        #endif
        guard scrolling, presenter.viewport.window != nil else { return false }

        #if DEBUG
        let frameDuration = published.aligner.frameDurationOverrideForTests ?? pump.currentFrameDuration
        #else
        let frameDuration = pump.currentFrameDuration
        #endif
        // Take the scroller's last scroll callback as the frame's start: between a deceleration's UI updates
        // `UIUpdateInfo.current(for:)` is nil, so UIKit tells no update's timing there
        let now = pump.currentTime, lastScroll = pump.lastScrollTime
        guard lastScroll.isFinite, now >= lastScroll else { return false }
        let sinceScroll = now - lastScroll
        return sinceScroll > frameDuration / 3.0 && sinceScroll < frameDuration * 1.5
    }

    /// Parks the queued late fill until the start of the next frame.
    func deferLateFillLanding() -> Bool {
        guard shouldDeferLateFill(), published.deferDrain() else { return false }
        #if DEBUG
        published.aligner.deferredCountForTests += 1
        #endif
        published.aligner.arm(session: self)
        return true
    }

    /// Cancels a parked fill's wait ahead of a synchronous landing, `drainFill()`, reset, or session teardown.
    func cancelDeferredFillLanding() {
        published.aligner.disarm()
        _ = published.cancelDeferred()
    }

    /// Lands a deferred fill immediately when scrolling ends or a non-fill batch arrives.
    func flushDeferredFillLanding(onlyIfNonFill: Bool = false) {
        if onlyIfNonFill, !published.hasNonFill { return }
        published.aligner.disarm()
        guard published.takeDeferred() else { return }
        landPublished(aligned: true)
    }

    func noteImmediatePublishedLanding() {
        #if DEBUG
        if case .fill? = published.peek()?.kind {
            published.aligner.immediateLandCountForTests += 1
        }
        #endif
    }
}
#else
final class FillLandingAligner {}

extension ExactSession {
    func deferLateFillLanding() -> Bool { false }
    func cancelDeferredFillLanding() {}
    func flushDeferredFillLanding(onlyIfNonFill: Bool = false) {}
    func noteImmediatePublishedLanding() {}
}
#endif
