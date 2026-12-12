// Stepped agent clock advances and data/then landing (LLP 1012 §2, LLP 1016 D5).
import Foundation

extension Agent {
    /// To `to`, and what is in flight lands before a timer fires — the
    /// runner keeps one request per target (LLP 1016 D5), so a tick's send
    /// would drop the reply of the one before it: the jump stops after each
    /// timer that sends, and its reply is waited for. Past the deadline, or
    /// 4096 stops, the rest is one advance. Each batch is applied; the last
    /// one is returned.
    /// `floor`: the host's clock is never set behind it while the runner catches up (LLP 1080.000 §12).
    func advanceStepped(to: Double, deadline: Date, floor: Double = -.infinity) -> Batch {
        // A seek stops at each hatch instant on the way (LLP 1075.003.000.001
        // §2.4): the runner is brought there, the ticks and `after`s due are
        // called on that instant's state, and what they asked is drained.
        let clock = session.natives
        while let instant = clock.hatchNextInstant, instant <= to {
            let batch = advanceRunner(to: max(instant, session.clock ?? instant), deadline: deadline, floor: floor)
            if batch.error != nil { return batch }
            if let limit = clock.fireHatchClock(at: session.clock ?? instant) {
                return Batch(ops: [], timers: batch.timers, motion: batch.motion, clock: session.clock, error: limit)
            }
        }
        let batch = advanceRunner(to: to, deadline: deadline, floor: floor)
        if batch.error == nil, let limit = clock.fireHatchClock(at: session.clock ?? to) {
            return Batch(ops: [], timers: batch.timers, motion: batch.motion, clock: session.clock, error: limit)
        }
        return batch
    }

    /// Stepped runner advance loop, counting request stops and `needsApply`
    /// yields separately so a valid change action finishes after 4096 stops.
    package static func advanceLoop(
        to: Double,
        step: (_ allowStop: Bool) -> (batch: Batch, at: Double, held: Bool, clock: Double?)
    ) -> Batch {
        var steps = 0
        var yields = 0
        while true {
            let (batch, at, held, clock) = step(steps < 4096)
            if batch.error != nil { return batch }
            if batch.needsApply {
                yields += 1
                if yields > 4096 {
                    return Batch(ops: [], timers: batch.timers, motion: batch.motion, clock: clock, error: "clock advance exceeded 4096 apply yields")
                }
                continue
            }
            // A stop at `to` may leave a timer due there: only a plain advance ends.
            if !held && at >= to { return batch }
            if held { steps += 1 }
        }
    }

    private func advanceRunner(to: Double, deadline: Date, floor: Double) -> Batch {
        // The agent's clock is a seek: frame tasks fire virtual frames (LLP 1073 D3).
        session.runtime.presentFrames(false)
        return Self.advanceLoop(to: to) { allowStop in
            guard session.canvases.waitUntilReady() else {
                return (Batch(ops: [], timers: false, motion: false, clock: session.clock, error: "canvas creation is still in flight"), to, false, session.clock)
            }
            // Deliver world records before later timers (LLP 1012, LLP 1046.003).
            let now = session.clock ?? floor
            let worlds = session.canvases.clock(settle: false)
            let next = worlds.nextTickAt.flatMap { $0 > now ? $0 : nil }
            let at = worlds.reply.isEmpty ? to : min(to, next ?? to, session.timerDue.flatMap { $0 > now ? $0 : nil } ?? to)
            // A data module's timer the last step released lands first too (exact-runner's `data_timers.rs`).
            let waited = (session.timerDue.map { $0 <= at } == true || session.timerLanding) && waitForReplies(until: deadline)
            let held = waited && allowStop
            let batch = session.runtime.advance(now: at, untilRequest: held)
            session.apply(batch)
            session.clock = max(floor, batch.clock ?? at)
            if batch.error == nil, let limit = session.natives.refreshHatchClock(at: session.clock ?? to) {
                return (Batch(ops: [], timers: batch.timers, motion: batch.motion, clock: session.clock, error: limit), at, held, session.clock)
            }
            return (batch, at, held, session.clock)
        }
    }

    /// Land due `then`s and change actions, applying each `needsApply` batch before continuing.
    func landDue(data: Bool = false, at now: () -> Double) -> (Batch, Double) {
        var batch = Batch(ops: [], timers: false, motion: false, clock: nil, error: nil)
        var time = 0.0
        for _ in 0...64 {
            batch = session.runtime.landDue(data ? .data : .replies)
            session.apply(batch)
            time = now()
            session.apply(session.runtime.tick(now: time))
            if batch.error != nil || !batch.needsApply { return (batch, time) }
        }
        return (Batch(ops: [], timers: batch.timers, motion: batch.motion, clock: batch.clock, error: "clock land exceeded 64 apply yields"), time)
    }

    /// `clock data`: the app's data lands — its deferred module activated
    /// (the turn after first draw), requests answered, and answer timers due
    /// at the current clock released. A test's first step waits for it.
    func landData(at from: Double) -> [String: Any] {
        let deadline = Date(timeIntervalSinceNow: Agent.settleBound)
        var answerTimerDue = false
        for round in 0...16 {
            while !session.dataActivated && Date() < deadline { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
            if !session.dataActivated { return ["clock": from, "settled": false, "reason": "data"] }
            if !drainLaunch(until: deadline) { return ["clock": from, "settled": false, "reason": "data"] }
            if !waitForReplies(until: deadline, orAnswerTimer: true) { return ["clock": from, "settled": false, "reason": "requests"] }
            let (batch, _) = landDue(data: round < 16, at: { from })
            if let e = batch.error { return ["error": "clock: \(e)", "clock": from] }
            let pending = pendingData()
            answerTimerDue = pending.answerTimerDue
            // A `then` that sent asks again; what it sends lands in the next round.
            if !batch.landing && !pending.requests && !answerTimerDue { return ["clock": from, "settled": true] }
        }
        return ["clock": from, "settled": false, "reason": answerTimerDue ? "answer-timers" : "requests"]
    }
}
