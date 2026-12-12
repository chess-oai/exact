import Foundation

/// Foundation owns each task's wake, tolerance and repeating phase.
final class NativeTaskTimers {
    struct Delivery {
        let cutoff: Double
        fileprivate let entry: Entry
        var row: NativeTimerWake { entry.row }
    }
    fileprivate final class Entry {
        var row: NativeTimerWake
        let timer: Timer
        var pending = false
        package init(_ row: NativeTimerWake, _ timer: Timer) { self.row = row; self.timer = timer }
    }
    private var entries: [UInt32: Entry] = [:]
    private var queue: [Delivery] = []
    private var epoch: Int?
    private var notification = false
    private let now: () -> Double
    private let date: () -> Date
    private let ready: () -> Void
    private(set) var rows: [NativeTimerWake] = []

    package init(now: @escaping () -> Double, date: @escaping () -> Date = Date.init, ready: @escaping () -> Void) {
        self.now = now; self.date = date; self.ready = ready
    }
    deinit { for entry in entries.values { entry.timer.invalidate() } }
    var nextDue: Double? { rows.map(\.due).min() }
    var hasReady: Bool { !queue.isEmpty }
    func matches(_ rows: [NativeTimerWake]?) -> Bool {
        (rows == nil || rows == self.rows) && entries.values.allSatisfy { $0.pending || $0.timer.isValid }
    }
    func cancel() {
        for entry in entries.values { entry.timer.invalidate() }
        entries.removeAll(); queue.removeAll(); rows.removeAll(); epoch = nil
    }
    private func arm(_ row: NativeTimerWake, epoch: Int, minDelay: Double = -Double.infinity) {
        entries.removeValue(forKey: row.index)?.timer.invalidate()
        // Keep the original deadline and full authored tolerance, including overdue firings
        let delay = max(minDelay, (row.due - now()) / 1000)
        let fireDate = date().addingTimeInterval(delay)
        let timer = SessionClockTimer.schedule(at: fireDate, every: row.once ? 0 : Double(row.interval) / 1000,
                                              tolerance: Double(row.tolerance) / 1000) { [weak self] timer in
            guard let self, self.epoch == epoch, let entry = self.entries[row.index], entry.timer === timer, !entry.pending else { return }
            let cutoff = self.now()
            if cutoff < entry.row.due {
                if entry.row.once { self.arm(entry.row, epoch: epoch, minDelay: 0.0001) }
                return
            }
            entry.pending = true
            self.queue.append(Delivery(cutoff: cutoff, entry: entry)); self.resume()
        }
        entries[row.index] = Entry(row, timer)
    }
    func update(_ rows: [NativeTimerWake]?, epoch: Int, enabled: Bool) {
        guard enabled else { cancel(); return }
        if self.epoch != epoch { cancel(); self.epoch = epoch }
        guard let rows else { resume(); return }
        self.rows = rows
        let wanted = Set(rows.map(\.index))
        for index in entries.keys.filter({ !wanted.contains($0) }) {
            entries.removeValue(forKey: index)?.timer.invalidate()
        }
        for row in rows {
            if let entry = entries[row.index], entry.row.generation == row.generation,
               entry.pending || entry.timer.isValid {
                entry.row = row
                continue
            }
            arm(row, epoch: epoch)
        }
        queue.removeAll { entries[$0.row.index] !== $0.entry }
        resume()
    }
    func resume(after delay: Double = 0) {
        guard hasReady, !notification else { return }
        notification = true
        let ask = { [weak self] in
            guard let self else { return }
            self.notification = false
            if self.hasReady { self.ready() }
        }
        if delay > 0 { DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: ask) } else { DispatchQueue.main.async(execute: ask) }
    }
    func take() -> Delivery? { queue.isEmpty ? nil : queue.removeFirst() }
    func complete(_ delivery: Delivery, retry: Bool, remaining: [NativeTimerWake]? = nil) {
        let entry = delivery.entry
        guard entries[entry.row.index] === entry else { resume(); return }
        // A busy or held answer keeps the firing at the front and asks for it again, a frame later: its entry stays
        // pending, so no later firing of the timer is queued, and a retry left for another batch to resume would stop
        // the task in an idle app until something else happened. (A frame later, not at once: a busy answer inside a
        // nested run loop would otherwise ask again on every turn of it.)
        if retry { queue.insert(delivery, at: 0); resume(after: 1.0 / 60); return }
        entry.pending = false
        if !entry.timer.isValid, let epoch {
            if let latest = remaining?.first(where: { $0.index == entry.row.index && $0.generation == entry.row.generation }) {
                arm(latest, epoch: epoch, minDelay: 0.0001)
            } else if remaining == nil, rows.contains(where: { $0.index == entry.row.index && $0.generation == entry.row.generation }) {
                arm(entry.row, epoch: epoch, minDelay: 0.0001)
            }
        }
        resume()
    }
    #if DEBUG
    func timerForTests(_ index: UInt32) -> Timer? { entries[index]?.timer }
    func pendingForTests(_ index: UInt32) -> Bool { entries[index]?.pending == true }
    #endif
}

extension ExactSession {
    /// A batch that changes nothing: it shows nothing new (`showsNothing`), has no orientation
    /// readback or non-refusal error and moves no wake lock (LLP 1125 D11) or work the app must
    /// finish (`Holds.swift`). A refused call's empty error batch changes nothing either: its error
    /// is logged by `logSkipped` without running a presentation pass that would re-publish owners.
    /// Its timer deadline is the caller's to compare. Its alerts and journal lines are no change:
    /// a caller that skips it logs them (`logSkipped`).
    func changesNothing(_ batch: Batch) -> Bool {
        showsNothing(batch) && batch.orientation == nil && (batch.error == nil || batch.refused) && batch.wakelock == nil && batch.mustFinish == nil && batch.deliveryHold == nil
    }
    /// A skipped batch's error, alerts and journal lines, written as `apply` writes them (LLP 1171 D1: never dropped).
    func logSkipped(_ batch: Batch) {
        if let e = batch.error { FileHandle.standardError.write(Data("exact: \(e)\n".utf8)) }
        reportAlerts(batch); logJournal(batch.journal)
        #if DEBUG
        onSkippedLogForTests?(batch.alerts, batch.journal)
        #endif
    }
    /// A batch that changes nothing the presenter shows: it leaves the screen as it is (no ops, control's
    /// viewless contents, LLP 1069.011 §9, page facts, navigation roots' tabs, or an orientation request that changes the lock or
    /// turns the scene), asks for or lets go no canvas image, and leaves the motion (and whether it only awaits the page's present), spatial, frame-task, canvas and owed-draw state as they stand.
    func showsNothing(_ batch: Batch) -> Bool {
        !batch.changesScreen && !presenter.orientationChangesScreen(batch) && batch.canvasImages.isEmpty && batch.canvasImagesDropped.isEmpty && batch.motion == frames.motion && batch.spatial == frames.spatial && batch.presentOnly == frames.presentOnly
            && batch.canvasOwed == canvasOwed && batch.canvas == frames.canvas2d && batch.frames == frames.tasks
    }
    func clockUnchanged(_ batch: Batch) -> Bool {
        batch.timerDueMs == timerDue && taskTimers.matches(batch.nativeTimers) && !taskTimers.hasReady
            && (hasEarlierBatch(than: batch.sequence) || (batch.landing == timerLanding && batch.timerWaits == timerAdmissions.waits))
    }
    func updateTimerState(_ batch: Batch) {
        taskTimers.update(batch.nativeTimers, epoch: generation, enabled: clock == nil && !ExactEnv.agentFreezes && state != .destroyed && !drainingForQuit)
        if drainingForQuit { timerAdmissions.takeover() } else { timerAdmissions.update(batch.timerWaits) }
    }
    /// A task's native firing that waited while a batch applied or owner work was in flight (`deliverNativeTimer`) is
    /// asked for again once neither holds it, whatever ended the hold: an answer applied, held or stale, or a check
    /// that withdrew its advance.
    func releaseWaitingFirings() { if !applying, !ownerInFlight, !drainingForQuit { taskTimers.resume() } }
    /// A firing waits in its queue while a batch applies or owner work is in flight, and is asked for again once neither
    /// holds it (`releaseWaitingFirings`).
    func deliverNativeTimer() {
        guard state != .destroyed, !drainingForQuit, clock == nil, !ExactEnv.agentFreezes, !applying, !ownerInFlight,
              let timer = taskTimers.take() else { return }
        followOffset()
        if postsTimerAdvances {
            advanceInFlight = true
            runtime.fireNativeTimerAsync(timer.row, now: timer.cutoff) { [weak self] completion in
                self?.publish(.advance, completion)
                DispatchQueue.main.async { [weak self] in
                    guard let self, runtime.accepts(completion.lease) else { return }
                    taskTimers.complete(timer, retry: completion.batch.busy || completion.batch.held, remaining: completion.batch.nativeTimers)
                }
            }
        } else {
            let batch = runtime.fireNativeTimer(timer.row, now: timer.cutoff)
            applyUnlessEmpty(batch)
            taskTimers.complete(timer, retry: batch.busy || batch.held, remaining: batch.nativeTimers)
        }
    }
}
