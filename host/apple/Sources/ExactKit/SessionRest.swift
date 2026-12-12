import Foundation

#if os(macOS)
/// Arms `ExactSession.rest()` once scrolling and batches have been still for
/// `delay` (matching iOS's `ScrollPump.restDelay`), so cold mutable-file
/// decodes and session caches trim at rest on macOS too.
final class MacRestScheduler {
    static let defaultDelay: TimeInterval = 2.0
    var delay: TimeInterval = defaultDelay
    var clock: () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }
    private var lastActivity: TimeInterval = 0
    private var timer: Timer?

    func noteActivity(presenter: Presenter) {
        lastActivity = clock()
        arm(after: delay, presenter: presenter)
    }

    func cancel() {
        timer?.invalidate()
        timer = nil
    }

    private func arm(after wait: TimeInterval, presenter: Presenter) {
        guard timer == nil else { return }
        timer = Timer.scheduledTimer(withTimeInterval: wait, repeats: false) { [weak self, weak presenter] _ in
            guard let self, let presenter else { return }
            self.timer = nil
            if presenter.viewport.liveScrollingNow || presenter.scrollers.contains(where: { presenter.views[$0]?.scroll?.liveScrollingNow == true }) {
                self.lastActivity = self.clock()
                self.arm(after: self.delay, presenter: presenter)
                return
            }
            let still = self.clock() - self.lastActivity
            if still < self.delay {
                self.arm(after: self.delay - still, presenter: presenter)
                return
            }
            presenter.session?.rest()
        }
    }

    deinit { timer?.invalidate() }
}
#endif

extension ExactSession {
    /// Scrolling has settled (`ScrollPump.restDelay` on iOS, `MacRestScheduler.defaultDelay`
    /// on macOS): cold pictures keep a bounded cache while cold mutable-file decodes go,
    /// cold shaped text and text pixels go, and the tree's storage comes back to its live
    /// nodes. The allocator returns the pages they leave.
    func rest() {
        runtime.trim()
        rasters?.trimCold(keeping: nil)
        text.dropColdShaped()
        if let m = text.measurer { Owner.shared.post { m.dropColdShaped() } }
        #if os(iOS) || os(tvOS)
        presenter.textRasters.dropKept()
        SymbolRasterCache.shared.clear()
        #endif
        DispatchQueue.global(qos: .utility).async { malloc_zone_pressure_relief(nil, 0) }
    }

}
