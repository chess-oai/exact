#if os(iOS)
import ObjectiveC
import UIKit

/// The keyboard as its window's guides give it (LLP 1123 D7): a guide that follows an undocked keyboard gives its
/// frame, docked or not, and one that does not has height only while it is docked. Each is the guide of a child that
/// fills the window, with the bottom safe area left out, so it gives the keyboard's own frame. A window's guides follow
/// an interactive dismissal before UIKit's notifications arrive, and a scaled sheet's own guide can end short of the
/// keyboard, so each owner reads this sample converted into its own view (`OwnerUpdateIOS`). It is made with the first
/// keyboard editor: a constraint gives its window a layout engine, which every view added later joins.
package final class KeyboardSampleIOS {
    /// The keyboard's frame in its window, and whether UIKit docks it.
    package struct Sample: Equatable {
        package var frame: CGRect
        package var docked: Bool
    }

    private let following = Probe(followsUndocked: true), docked = Probe(followsUndocked: false)

    nonisolated(unsafe) private static var key: UInt8 = 0

    /// `window`'s sampler, including while `install(in:)` is still inserting its probes.
    private static func associated(in window: UIWindow) -> KeyboardSampleIOS? {
        objc_getAssociatedObject(window, &key) as? KeyboardSampleIOS
    }

    /// `window`'s sampler once both of its probes belong to `window`; `nil` before `install(in:)`
    /// finishes inserting them or if either probe has left `window`.
    package static func existing(in window: UIWindow) -> KeyboardSampleIOS? {
        guard let sampler = associated(in: window), sampler.isAttached(to: window) else { return nil }
        return sampler
    }

    private func isAttached(to window: UIWindow) -> Bool {
        following.window === window && docked.window === window
    }

    /// Whether `view` is one of the two probes this sampler put in its window.
    package func isProbe(_ view: UIView) -> Bool { view === following || view === docked }

    #if DEBUG
    package static func resetForTesting(in window: UIWindow) {
        guard let sampler = associated(in: window) else { return }
        sampler.following.removeFromSuperview()
        sampler.docked.removeFromSuperview()
        objc_setAssociatedObject(window, &key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    #endif

    /// `window`'s sampler, made and put behind its other views on first use.
    @discardableResult
    package static func install(in window: UIWindow) -> KeyboardSampleIOS {
        if let sampler = associated(in: window) { return sampler }
        let sampler = KeyboardSampleIOS()
        // Associate before inserting probes: UIKit can post keyboard notifications synchronously
        // inside `insertSubview`, re-entering here before both probes are attached. `existing(in:)`
        // and `sample` stay `nil` until both probes belong to `window`, so updates stay `.unreported`.
        objc_setAssociatedObject(window, &key, sampler, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        for probe in [sampler.docked, sampler.following] {
            assert(probe.superview == nil, "keyboard sampler probe inserted more than once")
            probe.frame = window.bounds
            probe.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            window.insertSubview(probe, at: 0)
        }
        assert(associated(in: window) === sampler && existing(in: window) === sampler,
               "window's keyboard sampler changed during install")
        assert(sampler.docked.superview === window && sampler.following.superview === window,
               "keyboard sampler probes must belong to their window")
        assert(window.subviews.filter { $0 is Probe }.count == 2,
               "window must hold exactly two keyboard sampler probes")
        KeyboardDrag.joinPansUnderWay(in: window)
        return sampler
    }

    /// The scrollers whose pans are under way in this window, oldest first, each with what gives its padding in the
    /// window's points (`hold`): those in an interactive mode hold its dismiss padding and the keys follow them.
    private var holds: [(scroll: Held, padding: () -> CGFloat)] = []
    private struct Held { weak var scroll: UIScrollView? }
    /// Whether a drag holds the padding now, holders that left the window dropped first: while one does, the keys may
    /// be following it.
    package func holdsNow() -> Bool {
        if prune() { settlePadding() }
        return !holds.isEmpty
    }
    /// The bar's field the keys carried as this window's drags began (`KeyboardDrag.Carried`): decided by the first of
    /// a run of overlapping drags, from the keys at rest, and kept for the others till none holds the padding, or till
    /// the field stops editing, after which a drag's padding is its own until a new run decides again.
    package var carried: KeyboardDrag.Carried? {
        didSet {
            if let ends { NotificationCenter.default.removeObserver(ends) }
            ends = nil
            guard let field = carried?.field else { return }
            ends = NotificationCenter.default.addObserver(forName: UITextField.textDidEndEditingNotification, object: field, queue: .main) { [weak self] _ in
                self?.carried = nil
                self?.settlePadding()
            }
        }
    }
    private var ends: NSObjectProtocol?
    /// Whether this run of pans has decided `carried`.
    private var carriedDecided = false

    deinit {
        if let ends { NotificationCenter.default.removeObserver(ends) }
    }

    /// `scroll`'s drag holds the window's dismiss padding (LLP 1123 D7). UIKit keeps one per window, the value of the
    /// last guide whose value changed, from any view in the window but the window itself, and reads it throughout a
    /// drag, so Exact writes it on this one guide only: the padding of the newest drag that holds it, asked of it as the
    /// padding settles, and 0 once none does (§"Evidence: measured on expo/exact", "Keyboard dismissal"). A drag that
    /// holds it again keeps its place.
    package func hold(for scroll: UIScrollView, padding: @escaping () -> CGFloat) {
        if let i = holds.firstIndex(where: { $0.scroll.scroll === scroll }) { holds[i].padding = padding } else { holds.append((Held(scroll: scroll), padding)) }
        settlePadding()
    }

    /// `hold` with a padding that stays as given.
    package func hold(_ padding: CGFloat, for scroll: UIScrollView) { hold(for: scroll) { padding } }

    /// `scroll`'s drag ended, was cancelled or failed: it holds the padding no longer (`nil` for one already gone). In a
    /// batch the batch's end settles the window (`settle: false`), with whatever else the batch changed.
    package func release(_ scroll: UIScrollView?, settle: Bool = true) {
        holds.removeAll { $0.scroll.scroll === scroll }
        if settle { settlePadding() } else { dirty = true }
    }

    /// The dismiss padding Exact last wrote for this window.
    package var dismissPadding: CGFloat { following.keyboardLayoutGuide.keyboardDismissPadding }

    /// Whether a pan under way here is on a scroll view whose mode the keys follow.
    package var followsFinger: Bool {
        if prune() { settlePadding() }
        return holds.contains { $0.scroll.scroll.map(KeyboardDrag.interactive) ?? false }
    }

    /// Writes the padding again from the pans under way, their modes and paddings as they are now: at a batch's end,
    /// once per window, with every change the batch made. Nothing while no pan is under way.
    package func settle() {
        guard dirty || !holds.isEmpty || !waiting.isEmpty else { return }
        settlePadding()
    }
    /// A pan left during a batch, whose end settles the window (`release`).
    private var dirty = false
    /// Whether the previous settle had an active interactive pan following the finger (LLP 1039 D11).
    private var wasFollowingFinger = false

    /// Runs `work` on the main queue's next turn once no pan here is one the keys follow, after UIKit has ended the
    /// drag and set the keyboard's end; on the next turn too if none is now.
    package func whenFree(_ work: @escaping () -> Void) {
        waiting.append(work)
        releaseWaiting(free: !followsFinger)
    }
    private var waiting: [() -> Void] = []

    private func releaseWaiting(free: Bool) {
        guard free, !waiting.isEmpty else { return }
        let work = waiting
        waiting = []
        DispatchQueue.main.async { work.forEach { $0() } }
    }

    /// Writes the newest holder's padding, dropping holders that left the window; a write only on change, as one that
    /// leaves the guide's value as it was does nothing.
    private func settlePadding() {
        prune()
        dirty = false
        if holds.isEmpty { carried = nil; carriedDecided = false }
        // The newest holder whose drags the keys still follow: one whose dismissal changed while it held gives way
        let winner = holds.last(where: { $0.scroll.scroll.map(KeyboardDrag.interactive) ?? false })
        // Whether the keys carry the bar's search field is decided once for the window's run of pans, as the first
        // the keys follow appears, from the keys at rest then; a later one takes that, as the keys may be following a
        // finger by then and the field moves with them a little behind (LLP 1123 D7)
        if winner != nil, !carriedDecided, let window = following.window, let keys = sample?.frame {
            carried = KeyboardDrag.carried(in: window, keys: keys)
            carriedDecided = true
        }
        let padding = winner?.padding() ?? 0
        let guide = following.keyboardLayoutGuide
        if guide.keyboardDismissPadding != padding { guide.keyboardDismissPadding = padding }
        let nowFollowing = winner != nil
        if nowFollowing != wasFollowingFinger {
            wasFollowingFinger = nowFollowing
            if let window = following.window {
                if nowFollowing {
                    KeyboardGeometryCoordinatorIOS.shared.panDidBegin(in: window)
                } else {
                    KeyboardGeometryCoordinatorIOS.shared.panDidEnd(in: window)
                }
            }
        }
        releaseWaiting(free: winner == nil)
    }

    /// Drops the pans whose scroll views left the window, saying whether there were any: whoever drops one settles the
    /// padding after it, so the last one's goes with it.
    @discardableResult
    private func prune() -> Bool {
        let window = following.window, count = holds.count
        holds.removeAll { $0.scroll.scroll.map { $0.window !== window } ?? true }
        return holds.count != count
    }

    /// The keyboard in window coordinates, or nil while hidden or either probe is detached.
    /// During a back swipe UIKit can leave the docked guide beside the window even after the next editor
    /// brings the keys back. Use the window's width only when the reported keyboard spans it (LLP 1123 D7).
    /// A departing keyboard's end frame lies below the screen or beside the window.
    package var sample: Sample? {
        guard let window = following.window, isAttached(to: window) else { return nil }
        let guide = following.keyboardLayoutGuide.layoutFrame
        guard guide.height > 0 else { return nil }
        var frame = following.convert(guide, to: window)
        let isDocked = docked.keyboardLayoutGuide.layoutFrame.height > 0, bounds = window.bounds
        if isDocked, frame.minX >= bounds.maxX || frame.maxX <= bounds.minX,
           let shown = KeyboardGeometryCoordinatorIOS.shared.shownKeys(in: window),
           shown.minX <= bounds.minX + 0.5, shown.maxX >= bounds.maxX - 0.5 {
            frame.origin.x = bounds.minX
            frame.size.width = bounds.width
        }
        return Sample(frame: frame, docked: isDocked)
    }

    /// The keyboard's `UITrackingLayoutGuide` near/away edge state in physical order (top, right,
    /// bottom, left), or `nil` while the sampler is not attached to its window (LLP 1123 D6, D7).
    package var tracking: OwnerUpdateWire.KeyboardTracking? {
        guard let window = following.window, isAttached(to: window) else { return nil }
        let rtl = following.effectiveUserInterfaceLayoutDirection == .rightToLeft
        let near = [
            following.nearTop.isActive,
            rtl ? following.nearLeading.isActive : following.nearTrailing.isActive,
            following.nearBottom.isActive,
            rtl ? following.nearTrailing.isActive : following.nearLeading.isActive,
        ]
        let away = [
            following.awayTop.isActive,
            rtl ? following.awayLeading.isActive : following.awayTrailing.isActive,
            following.awayBottom.isActive,
            rtl ? following.awayTrailing.isActive : following.awayLeading.isActive,
        ]
        return OwnerUpdateWire.KeyboardTracking(near: near, away: away)
    }

    /// A clear child the size of its window that takes no touches and no accessibility, whose zero-size dependent
    /// keeps its guide in the window's layout, so the guide's frame is UIKit's as it moves.
    private final class Probe: UIView {
        let nearTop: NSLayoutConstraint
        let nearBottom: NSLayoutConstraint
        let nearLeading: NSLayoutConstraint
        let nearTrailing: NSLayoutConstraint
        let awayTop: NSLayoutConstraint
        let awayBottom: NSLayoutConstraint
        let awayLeading: NSLayoutConstraint
        let awayTrailing: NSLayoutConstraint

        init(followsUndocked: Bool) {
            let dependent = UIView()
            let probe = { dependent.widthAnchor.constraint(equalToConstant: 0) }
            nearTop = probe()
            nearBottom = probe()
            nearLeading = probe()
            nearTrailing = probe()
            awayTop = probe()
            awayBottom = probe()
            awayLeading = probe()
            awayTrailing = probe()
            super.init(frame: .zero)
            isUserInteractionEnabled = false
            accessibilityElementsHidden = true
            keyboardLayoutGuide.usesBottomSafeArea = false
            keyboardLayoutGuide.followsUndockedKeyboard = followsUndocked
            dependent.isHidden = true
            dependent.translatesAutoresizingMaskIntoConstraints = false
            addSubview(dependent)
            NSLayoutConstraint.activate([
                dependent.topAnchor.constraint(equalTo: keyboardLayoutGuide.topAnchor),
                dependent.leadingAnchor.constraint(equalTo: keyboardLayoutGuide.leadingAnchor),
                dependent.widthAnchor.constraint(equalToConstant: 0),
                dependent.heightAnchor.constraint(equalToConstant: 0),
            ])
            if followsUndocked {
                keyboardLayoutGuide.setConstraints([nearTop], activeWhenNearEdge: .top)
                keyboardLayoutGuide.setConstraints([nearBottom], activeWhenNearEdge: .bottom)
                keyboardLayoutGuide.setConstraints([nearLeading], activeWhenNearEdge: .leading)
                keyboardLayoutGuide.setConstraints([nearTrailing], activeWhenNearEdge: .trailing)
                keyboardLayoutGuide.setConstraints([awayTop], activeWhenAwayFrom: .top)
                keyboardLayoutGuide.setConstraints([awayBottom], activeWhenAwayFrom: .bottom)
                keyboardLayoutGuide.setConstraints([awayLeading], activeWhenAwayFrom: .leading)
                keyboardLayoutGuide.setConstraints([awayTrailing], activeWhenAwayFrom: .trailing)
            }
        }

        required init?(coder: NSCoder) { nil }
    }
}
#endif
