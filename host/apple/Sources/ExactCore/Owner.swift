// The one thread that owns every Rust runtime in the process.
// @ref LLP 1072 T1/T2/T5 — the registry, runners, kernels and data sources
// live here from `exact_create` to `exact_destroy`; main submits each call as
// one job and waits for it. The owner reaches main only through `callMain`,
// which main serves from its wait loop, so neither ever waits on the other
// while the other waits on it.
import Foundation
package final class Owner: @unchecked Sendable {
    package static let shared = Owner()

    // A job's and a call's body is released before its waiter is woken: the
    // waiter's non-escaping closure must have no other owner when it returns.
    private final class Job {
        var body: (() -> Void)?
        var done = false
        /// Signalled when the job is done, or when a call waits for main.
        let wake: DispatchSemaphore
        /// Whether `jobsAsked` counts it.
        let counted: Bool
        /// Whether this job is an off-main collection fill slice (LLP 1072 §3).
        let isFill: Bool
        init(_ body: @escaping () -> Void, wake: DispatchSemaphore = DispatchSemaphore(value: 0), counted: Bool = true, isFill: Bool = false) {
            self.body = body
            self.wake = wake
            self.counted = counted
            self.isFill = isFill
        }
    }
    private final class MainCall {
        var body: (() -> Void)?
        /// 0 posted, 1 claimed, 2 done: each call runs once.
        var state = 0
        var done: DispatchSemaphore?
        init(_ body: @escaping () -> Void, done: DispatchSemaphore? = nil) {
            self.body = body
            self.done = done
        }
    }

    // One lock guards the queues and states; semaphores carry the wakes, so
    // each side wakes only the thread that waits: a round trip is two wakes.
    private let lock = NSLock()
    private let work = DispatchSemaphore(value: 0)
    private var jobs: [Job] = []
    #if DEBUG
    private var posts = 0
    package var postedJobsForTests: Int { lock.withLock { posts } }
    #endif
    /// Notifications (T5): run after the job that posted them.
    private var later: [Job] = []
    private var mailbox: [MainCall] = []
    private var scrolls = ScrollMailbox()
    /// Wakes `sync` and `callMain` waited on, kept for the next: a semaphore
    /// makes its kernel object at its first wait, a Mach call that a frame
    /// task's sixty syncs a second each paid. A `sync` wake is signalled only
    /// under `lock` and drained under it before return; a `callMain` call is
    /// claimed once under `lock` and `wake.wait()` consumes that single signal
    /// before return, so no wake goes back holding a count.
    private var spareWakes: [DispatchSemaphore] = []
    /// Counted jobs the owner has begun, and uncounted ones waiting.
    private var started: UInt64 = 0, uncounted = 0
    /// How many counted jobs the owner has begun: in one, its number.
    package var jobsBegun: UInt64 { lock.withLock { started } }
    /// The counted jobs the owner has begun and those waiting: a reply read
    /// when `jobsBegun` was `n` had no counted job begin after the read, or
    /// wait, while this is still `n`.
    package var jobsAsked: UInt64 { lock.withLock { started + UInt64(jobs.count - uncounted + later.count) } }
    /// The job main is waiting on: a call for main wakes it.
    private var mainWaits: Job?
    /// Whether the owner thread is executing a job, whether that job is a fill
    /// slice, and main-thread wakes awaiting an empty queue (`whenIdle`).
    private var running = false
    private var runningIsFill = false
    private var idleWaiters: [() -> Void] = []
    private var thread: pthread_t?
    /// Main is running a call the owner waits on (T5): it cannot wait on
    /// the owner. Touched on main only.
    private var serving = 0

    private init() {
        let started = DispatchSemaphore(value: 0)
        let worker = Thread { [self] in
            lock.lock()
            thread = pthread_self()
            lock.unlock()
            started.signal()
            run()
        }
        worker.name = "exact.owner"
        worker.qualityOfService = .userInteractive
        // Owner-thread stack size (8 MiB), matching Android (`host/android/canvas/src/main/java/dev/exact/canvas/Owner.kt`)
        // and Windows (`host/windows/src/lib.rs`, `exact_runner::OWNER_STACK_BYTES`) so view nesting depth does not depend on the host.
        worker.stackSize = 8 << 20
        worker.start()
        started.wait()
    }

    /// Whether the caller is the owner thread.
    package var isOwner: Bool {
        // Set before `init` returns, and never again.
        guard let thread else { return false }
        return pthread_equal(pthread_self(), thread) != 0
    }

    /// Native layout during a served callback must wait before asking the
    /// owner again; otherwise its resize is refused while the view has moved.
    package var isServingMain: Bool { Thread.isMainThread && serving > 0 }

    /// Serve any pending `callMain` requests from `exact.owner` without blocking.
    /// Called at launch checkpoints so speculative background boot does not stall
    /// on main-thread UIKit measurements while UIKit constructs the scene and window.
    package func drainMainCalls() {
        guard Thread.isMainThread else { return }
        while true {
            lock.lock()
            let call = mailbox.first(where: { $0.state == 0 })
            if let call { claim(call) }
            lock.unlock()
            guard let call else { return }
            serve(call)
        }
    }

    /// Whether the owner thread is executing a job or has queued jobs waiting.
    package var isBusy: Bool {
        lock.withLock { running || !jobs.isEmpty || !later.isEmpty }
    }

    /// Whether any non-fill job (a timer commit, reply, notice, or another
    /// session's work) is running or queued on the owner thread.
    package var hasNonFillWork: Bool {
        lock.withLock { (running && !runningIsFill) || !later.isEmpty || jobs.contains(where: { !$0.isFill }) }
    }

    /// Run `body` on main once the owner finishes its current queue (or on the
    /// next main-queue turn if already idle).
    package func whenIdle(_ body: @escaping () -> Void) {
        let idle = lock.withLock { () -> Bool in
            if !running && jobs.isEmpty && later.isEmpty { return true }
            idleWaiters.append(body)
            return false
        }
        if idle { DispatchQueue.main.async(execute: body) }
    }

    private func run() {
        while true {
            work.wait()
            lock.lock()
            // A notification was posted during an earlier job: it goes first.
            let job = later.isEmpty ? jobs.removeFirst() : later.removeFirst()
            if job.counted { started &+= 1 } else { uncounted -= 1 }
            running = true
            runningIsFill = job.isFill
            lock.unlock()
            autoreleasepool { drainOffsets(); job.body?() }
            var idle: [() -> Void] = []
            lock.lock()
            job.body = nil
            job.done = true
            job.wake.signal()
            running = false
            runningIsFill = false
            if jobs.isEmpty && later.isEmpty && !idleWaiters.isEmpty {
                idle = idleWaiters
                idleWaiters.removeAll(keepingCapacity: true)
            }
            lock.unlock()
            if !idle.isEmpty {
                DispatchQueue.main.async {
                    for wake in idle { wake() }
                }
            }
        }
    }

    /// Run `body` on the owner and return its result; on the owner, inline.
    /// Main waits, serving the owner's `callMain` requests meanwhile. From a
    /// call main serves for the owner, nothing can run: `busy` answers.
    package func sync<T>(_ body: () -> T, busy: @autoclosure () -> T) -> T {
        if isOwner { drainOffsets(); return body() }
        let main = Thread.isMainThread
        if main && serving > 0 {
            NSLog("exact: a runtime call from inside a callback the owner is waiting on was refused (LLP 1072 T5)")
            return busy()
        }
        if main { HostPhases.shared.count(.ownerSync) }
        // Main's wait is the runtime phase of a late frame (LLP 1142 D1).
        let phase = main ? HostPhases.shared.begin(.runtime) : false
        defer { HostPhases.shared.end(phase) }
        return withoutActuallyEscaping(body) { body in
            var result: T?
            lock.lock()
            let job = Job({ result = body() }, wake: spareWakes.popLast() ?? DispatchSemaphore(value: 0))
            jobs.append(job)
            if main { mainWaits = job }
            lock.unlock()
            work.signal()
            while true {
                lock.lock()
                if job.done {
                    if main { mainWaits = nil }
                    while job.wake.wait(timeout: .now()) == .success {}
                    spareWakes.append(job.wake)
                    // What the job posted for main (`postMain`) is done before main reads its result
                    let posted = main ? mailbox : []
                    for call in posted { claim(call) }
                    lock.unlock()
                    for call in posted { serve(call) }
                    break
                }
                // A call posted before this job was registered is served too.
                let call = main ? mailbox.first(where: { $0.state == 0 }) : nil
                if let call { claim(call) }
                lock.unlock()
                if let call { serve(call) } else { job.wake.wait() }
            }
            return result!
        }
    }

    package func sync<T>(_ body: () -> T) -> T {
        sync(body, busy: Owner.unserved())
    }

    private static func unserved<T>() -> T {
        preconditionFailure("exact: a runtime call from inside a callback the owner is waiting on (LLP 1072 T5)")
    }

    /// Run `body` on the owner after the jobs before it, without waiting
    /// (LLP 1072 T3: the collection fill). What it produces goes back to
    /// main by its own publication. `counted: false` for a read that begins
    /// no work (a metric's): `jobsAsked` leaves it out.
    package func post(counted: Bool = true, isFill: Bool = false, _ body: @escaping () -> Void) {
        lock.lock()
        jobs.append(Job(body, counted: counted, isFill: isFill))
        if !counted { uncounted += 1 }
        #if DEBUG
        posts += 1
        #endif
        lock.unlock()
        work.signal()
    }

    /// Replace a scroll fact without waking the owner. Every job reads the
    /// latest facts before running, including jobs for another runtime.
    package func noteScroll(_ values: ScrollMailbox.Values, observing: Bool = false) {
        lock.lock()
        let note = scrolls.record(values, observing: observing)
        guard observing else { lock.unlock(); return }
        if isOwner { lock.unlock(); applyScroll(note); return }
        jobs.append(Job { self.applyScroll(note) })
        #if DEBUG
        posts += 1
        #endif
        lock.unlock()
        work.signal()
    }
    private func applyScroll(_ note: ScrollMailbox.Note) {
        if lock.withLock({ scrolls.claim(note) }) { note.values.apply() }
    }
    private func drainOffsets() {
        let pending = lock.withLock { scrolls.take() }
        for note in pending { applyScroll(note) }
    }
    #if DEBUG
    package var pendingScrollsForTests: Int { lock.withLock { scrolls.pending } }
    #endif

    /// Give the stack pages under the boot back. A boot's decode, realize
    /// and first layout reach some 180 KB down this thread's 8 MB stack,
    /// which then idles near its top. Posted as a job, so everything under
    /// its frame is dead.
    package func releaseIdleStack() {
        post { releaseStackBelowCaller() }
    }

    /// A notification (T5): on the owner, now; from anywhere else, queued
    /// in order behind the jobs before it, never waited for.
    package func notify(_ body: @escaping () -> Void) {
        if isOwner { body() } else { post(body) }
    }

    /// A notification (T5): synchronous, unless main is serving a callback
    /// the owner waits on; then it runs after the owner's current job.
    package func syncOrLater(_ body: @escaping () -> Void) {
        if isOwner { body(); return }
        if Thread.isMainThread && serving > 0 {
            lock.lock()
            later.append(Job(body))
            lock.unlock()
            work.signal()
            return
        }
        sync(body, busy: ())
    }

    /// Run `body` on main and wait for it. From the owner this is the one
    /// door (T5): main serves it from its wait loop, or from a main-queue
    /// hop when it is not waiting. From main, inline; from any other thread,
    /// as `DispatchQueue.main.sync` always did.
    package func callMain<T>(_ body: () -> T) -> T {
        if Thread.isMainThread { return body() }
        guard isOwner else { return DispatchQueue.main.sync(execute: body) }
        return withoutActuallyEscaping(body) { body in
            var result: T?
            lock.lock()
            let wake = spareWakes.popLast() ?? DispatchSemaphore(value: 0)
            let call = MainCall({ result = body() }, done: wake)
            mailbox.append(call)
            mainWaits?.wake.signal()
            lock.unlock()
            // Main may be about to wait on a job; the wait loop checks the
            // mailbox first, and this hop covers main not waiting at all.
            DispatchQueue.main.async { [self] in
                lock.lock()
                let mine = call.state == 0
                if mine { claim(call) }
                lock.unlock()
                if mine { serve(call) }
            }
            wake.wait()
            lock.lock()
            call.done = nil
            spareWakes.append(wake)
            lock.unlock()
            return result!
        }
    }

    /// Run `body` on main without waiting for it: from main, now; from the owner, in order with its other calls for
    /// main, before main returns from a `sync` it waits in (so before it reads that job's result) or at main's next
    /// turn; from any other thread, at main's next turn.
    package func postMain(_ body: @escaping () -> Void) {
        if Thread.isMainThread { return body() }
        guard isOwner else { return DispatchQueue.main.async(execute: body) }
        let call = MainCall(body)
        lock.lock()
        mailbox.append(call)
        mainWaits?.wake.signal()
        lock.unlock()
        DispatchQueue.main.async { [self] in
            lock.lock()
            let mine = call.state == 0
            if mine { claim(call) }
            lock.unlock()
            if mine { serve(call) }
        }
    }

    /// Take a posted call for main; the lock is held.
    private func claim(_ call: MainCall) {
        call.state = 1
        mailbox.removeAll { $0 === call }
    }

    /// Run a claimed call on main, then release its waiter.
    private func serve(_ call: MainCall) {
        serving += 1
        call.body?()
        serving -= 1
        lock.lock()
        call.body = nil
        call.state = 2
        let done = call.done
        lock.unlock()
        done?.signal()
    }
}

/// Give back the pages of the calling thread's stack below the caller's
/// frame, which the caller knows hold only dead frames. Pages a call touched
/// stay dirty, in the footprint, until released; a later call that reaches
/// as deep gets them back zero-filled. One page stays under this frame for
/// the red zone and `madvise`'s own callees.
@inline(never)
package func releaseStackBelowCaller() {
    var marker = 0
    let frame = withUnsafeMutablePointer(to: &marker) { UInt(bitPattern: $0) }
    let me = pthread_self()
    let top = UInt(bitPattern: pthread_get_stackaddr_np(me))
    let low = top - UInt(pthread_get_stacksize_np(me))
    let page = UInt(vm_page_size)
    let end = (frame & ~(page - 1)) - page
    guard end > low, let start = UnsafeMutableRawPointer(bitPattern: low) else { return }
    _ = madvise(start, Int(end - low), MADV_FREE_REUSABLE)
}
