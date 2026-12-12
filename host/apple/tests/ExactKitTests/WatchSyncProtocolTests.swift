import XCTest
@testable import ExactWatchSync

/// `WatchReceive` and `WatchSend` searched over every order of events a small world
/// allows, and named cases for single orderings.
///
/// A world holds a machine's state and what the machine cannot see: WCSession, the
/// store, the app. A move is one outside event. Effects are performed as the adapters
/// perform them (`run`), and an effect that can fail branches the search. Counters
/// bound the world (contexts, store versions, faults), so the search ends by itself.
final class WatchSyncProtocolTests: XCTestCase {
    // MARK: Search

    /// Answers each choice an effect asks for from a script; a choice past its end is
    /// recorded so the search can try every answer.
    struct Chooser {
        let script: [Int]
        var asked = 0
        var wanted: Int?
        mutating func pick(_ options: Int) -> Int {
            defer { asked += 1 }
            if asked < script.count { return script[asked] }
            if wanted == nil { wanted = options }
            return 0
        }
    }

    /// Every world `body` reaches from `world`, over every answer to its choices.
    static func branches<World>(_ world: World, _ body: (inout World, inout Chooser) -> Void) -> [World] {
        var reached: [World] = [], scripts: [[Int]] = [[]]
        while let script = scripts.popLast() {
            var next = world, chooser = Chooser(script: script)
            body(&next, &chooser)
            if let options = chooser.wanted {
                scripts.append(contentsOf: (0..<options).map { script + [$0] })
            } else {
                reached.append(next)
            }
        }
        return reached
    }

    /// Visits every reachable world once, breadth first, until `check` names a
    /// violation. Answers how many worlds it visited.
    static func search<World: Hashable>(from start: World, limit: Int, moves: (World) -> [World], check: (World) -> String?) -> (worlds: Int, violation: String?) {
        var seen: Set<World> = [start], queue = [start], next = 0
        while next < queue.count {
            let world = queue[next]
            next += 1
            if let violation = check(world) { return (next, "\(violation): \(world)") }
            guard seen.count < limit else { return (next, "the search did not end within \(limit) worlds") }
            for reached in moves(world) where seen.insert(reached).inserted { queue.append(reached) }
        }
        return (next, nil)
    }

    // MARK: The watch

    enum Seen: Hashable {
        case nothing
        /// The read overlapped an unfinished import and kept no value.
        case incomplete
        case store(Int?)
    }

    struct Watch: Hashable {
        var s = WatchReceive.State()
        var activating = false
        var activated = false
        /// The newest context WCSession holds, by number.
        var retained: Int?
        var contexts = 0
        /// Contexts this watch can never open (another installation's key).
        var unopenable: Set<Int> = []
        var hybrid: Set<Int> = []
        var rejectedHybrid: Set<Int> = []
        var openedHybrid = false
        var staged = false
        var rejectedStaged = false
        var markerRetired = false
        var keyDeleted = false
        /// The context the store holds whole, including that snapshot's removals.
        var imported: Int?
        /// An import began and did not finish.
        var journal = false
        var launched = false
        var opened = false
        /// What the live session last read.
        var session = Seen.nothing
        var subscribed = false
        /// WatchConnectivity took the last publication of the key.
        var published = false
        var publishedWithClassic: Bool?
        var faults = 0
        var restarts = 0
        var violation: String?

        static let contextLimit = 3, faultLimit = 3, restartLimit = 1

        var durablyRetired: Bool { markerRetired || keyDeleted || staged }
        var importable: Bool {
            retained.map {
                $0 != imported && !unopenable.contains($0) && !rejectedHybrid.contains($0)
                    && (!durablyRetired || hybrid.contains($0))
            } ?? false
        }
        var read: Seen { journal ? .incomplete : .store(imported) }

        mutating func require(_ condition: Bool, _ message: @autoclosure () -> String) {
            if !condition, violation == nil { violation = message() }
        }

        mutating func feed(_ event: WatchReceive.Event, _ chooser: inout Chooser) {
            var state = s
            WatchReceive.run(&state, event) { effect in
                switch effect {
                case .activate:
                    require(!activating, "activated twice at once")
                    switch chooser.pick(faults < Self.faultLimit ? 3 : 2) {
                    case 0: activating = true
                    case 1:
                        activated = true
                        return .activated
                    default:
                        faults += 1
                        return .activationFailed
                    }
                case let .reconcile(context):
                    require(activated || !context, "the retained context was read before activation completed")
                    let fault = faults < Self.faultLimit
                    if context, let retained, rejectedHybrid.contains(retained) {
                        if !durablyRetired {
                            if faults < Self.faultLimit, chooser.pick(2) == 1 {
                                faults += 1
                                return .reconciled(.failed, ready: !journal, retired: rejectedStaged)
                            }
                            rejectedStaged = true
                            // Decrypt fails; clearStage either deletes the rejected file or fails and owes cleanup.
                            if faults < Self.faultLimit, chooser.pick(2) == 1 {
                                faults += 1
                                return .reconciled(.failed, ready: !journal, retired: true)
                            }
                            rejectedStaged = false
                        }
                        return .reconciled(.settled, ready: !journal, retired: (durablyRetired && (!markerRetired || !keyDeleted || staged)) || rejectedStaged)
                    }
                    if context, importable, let retained {
                        let isHybrid = hybrid.contains(retained)
                        require(isHybrid || !openedHybrid, "format 1 opened after format-2 authentication")
                        var didRetire = false
                        if isHybrid {
                            if !durablyRetired {
                                // Stage the candidate format-2 envelope before opening.
                                if faults < Self.faultLimit, chooser.pick(2) == 1 {
                                    faults += 1
                                    return .reconciled(.failed, ready: !journal, retired: rejectedStaged)
                                }
                                staged = true
                                rejectedStaged = false
                            }
                            openedHybrid = true
                            if !markerRetired || !keyDeleted || staged {
                                if !markerRetired {
                                    if faults < Self.faultLimit, chooser.pick(2) == 1 {
                                        faults += 1
                                    } else {
                                        markerRetired = true
                                    }
                                }
                                if !keyDeleted {
                                    if faults < Self.faultLimit, chooser.pick(2) == 1 {
                                        faults += 1
                                    } else {
                                        keyDeleted = true
                                    }
                                }
                                if markerRetired && keyDeleted {
                                    staged = false
                                }
                                if keyDeleted {
                                    didRetire = true
                                } else {
                                    return .reconciled(.failed, ready: !journal, retired: true)
                                }
                            }
                        }
                        let publishOwed = didRetire || rejectedStaged
                        switch chooser.pick(faults < Self.faultLimit ? 4 : 1) {
                        case 0:
                            imported = retained; journal = false
                            return .reconciled(.applied, ready: true, retired: publishOwed)
                        case 1:
                            // The store refused before the journal was written.
                            faults += 1
                            return .reconciled(.failed, ready: !journal, retired: publishOwed)
                        case 2:
                            // A value write failed: the journal stands.
                            faults += 1; journal = true
                            return .reconciled(.failed, ready: false, retired: publishOwed)
                        default:
                            // Imported, but the readiness request failed.
                            faults += 1; imported = retained; journal = false
                            return .reconciled(.applied, ready: false, retired: publishOwed)
                        }
                    }
                    switch chooser.pick(fault ? 2 : 1) {
                    case 0: return .reconciled(.settled, ready: !journal, retired: context && ((durablyRetired && (!markerRetired || !keyDeleted || staged)) || rejectedStaged))
                    default:
                        faults += 1
                        return .reconciled(.failed, ready: false)
                    }
                case .open:
                    require(!opened, "readers opened twice")
                    require(!journal, "readers opened over an unfinished import")
                    opened = true
                case .fail: require(!opened, "an open store was reported unreadable")
                case .refresh:
                    require(subscribed, "a refresh had no session to reach")
                    session = read
                case .reloadComplications: break
                case .publishKey:
                    require(activated, "the key was published before activation")
                    if rejectedStaged {
                        if faults < Self.faultLimit, chooser.pick(2) == 1 {
                            faults += 1
                            published = false
                            return .published(false)
                        }
                        rejectedStaged = false
                    }
                    if durablyRetired && (!markerRetired || !keyDeleted || staged) {
                        if !markerRetired {
                            if faults < Self.faultLimit, chooser.pick(2) == 1 { faults += 1 }
                            else { markerRetired = true }
                        }
                        if !keyDeleted {
                            if faults < Self.faultLimit, chooser.pick(2) == 1 { faults += 1 }
                            else { keyDeleted = true }
                        }
                        guard markerRetired && keyDeleted else {
                            published = false
                            return .published(false)
                        }
                        staged = false
                    }
                    published = chooser.pick(faults < Self.faultLimit ? 2 : 1) == 0
                    if published { publishedWithClassic = !durablyRetired } else { faults += 1 }
                    return .published(published)
                case .schedule: break
                }
                return nil
            }
            s = state
        }

        /// Each outside event that can happen next, with every outcome of its effects.
        func moves() -> [Watch] {
            var all: [Watch] = []
            func move(_ body: @escaping (inout Watch, inout Chooser) -> Void) {
                all += WatchSyncProtocolTests.branches(self, body)
            }
            if !launched { move { w, c in w.launched = true; w.feed(.launch, &c) } }
            move { w, c in w.feed(.scene(active: !w.s.sceneActive), &c) }
            if activating {
                move { w, c in w.activating = false; w.activated = true; w.feed(.activated, &c) }
                if faults < Self.faultLimit {
                    move { w, c in w.activating = false; w.faults += 1; w.feed(.activationFailed, &c) }
                }
            }
            if contexts < Self.contextLimit {
                let maxFormat = rejectedHybrid.isEmpty ? 3 : 2
                for format in 0...maxFormat {
                    move { w, c in
                        w.contexts += 1; w.retained = w.contexts
                        if format == 0 { w.unopenable.insert(w.contexts) }
                        if format == 2 { w.hybrid.insert(w.contexts) }
                        if format == 3 { w.rejectedHybrid.insert(w.contexts) }
                        // WCSession delivers to an activated session; otherwise it keeps the context.
                        if w.activated { w.feed(.context, &c) }
                    }
                }
            }
            if opened, session == .nothing { move { w, _ in w.session = w.read } }
            if session != .nothing, !subscribed { move { w, c in w.subscribed = true; w.feed(.subscribed, &c) } }
            if s.timer { move { w, c in w.feed(.retry, &c) } }
            if restarts < Self.restartLimit {
                // The process ends. The store and WCSession's retained context outlive it.
                move { w, _ in
                    var next = Watch()
                    (next.retained, next.contexts, next.unopenable) = (w.retained, w.contexts, w.unopenable)
                    (next.hybrid, next.rejectedHybrid, next.staged, next.rejectedStaged, next.markerRetired, next.keyDeleted, next.openedHybrid) =
                        (w.hybrid, w.rejectedHybrid, w.staged, w.rejectedStaged, w.markerRetired, w.keyDeleted, w.openedHybrid)
                    (next.imported, next.journal, next.faults, next.restarts) = (w.imported, w.journal, w.faults, w.restarts + 1)
                    w = next
                }
            }
            return all
        }

        mutating func check() {
            require(activating == (s.link == .activating), "the link disagrees with WCSession")
            require(opened == (s.readers == .open), "readers disagree with the boot")
            require(!s.sceneActive || !WatchReceive.owed(s) || s.timer, "owed work has no retry scheduled")
            require(!activated || !importable || s.held, "a delivered context was forgotten before it was imported")
            require(journal || session == .nothing || session == .store(imported) || (!subscribed && s.refreshOwed),
                    "readers older than the last applied snapshot, including its removals, were not invalidated")
            require(!activated || published || s.keyOwed, "a refused publication of the key was forgotten")
            require(!durablyRetired || openedHybrid, "format 1 was retired before a format-2 open")
            require(!openedHybrid || durablyRetired, "format-2 authentication lost durability across restart")
            require(!activated || !durablyRetired || (publishedWithClassic == false && markerRetired && keyDeleted && !staged) || s.keyOwed, "retirement was not published or owed")
            require(!activated || !rejectedStaged || s.keyOwed, "failed cleanup of rejected staged envelope was forgotten")
            if let imported { require(!hybrid.contains(imported) || keyDeleted, "format 2 imported before format-1 key deletion") }
        }

        /// Local readers make progress even if activation never answers. Before
        /// activation they see only what the last applied context left in the store.
        mutating func settleOffline() {
            guard !activated else { return }
            var chooser = Chooser(script: Array(repeating: 0, count: 64))
            let before = opened
            faults = Self.faultLimit
            for _ in 0..<8 {
                if !launched { launched = true; feed(.launch, &chooser) }
                else if !s.sceneActive { feed(.scene(active: true), &chooser) }
                else if s.timer { feed(.retry, &chooser) }
                else { break }
            }
            if journal {
                require(opened == before, "offline readers opened over an unfinished import")
            } else {
                require(opened, "local readers waited for activation")
                if session == .nothing { session = read }
                if !subscribed { subscribed = true; feed(.subscribed, &chooser) }
                require(session == .store(imported), "offline readers did not read the last applied snapshot")
            }
        }

        /// With no more faults and no new context, everything owed finishes.
        mutating func settle() {
            var chooser = Chooser(script: Array(repeating: 0, count: 64))
            let before = opened
            faults = Self.faultLimit
            for _ in 0..<32 {
                if !launched { launched = true; feed(.launch, &chooser) }
                else if !s.sceneActive { feed(.scene(active: true), &chooser) }
                else if activating { activating = false; activated = true; feed(.activated, &chooser) }
                else if s.timer { feed(.retry, &chooser) }
                else if opened, session == .nothing { session = read }
                else if session != .nothing, !subscribed { subscribed = true; feed(.subscribed, &chooser) }
                else { break }
            }
            require(published, "the key was never published")
            require(!rejectedStaged, "rejected staged envelope was never cleaned up")
            require(!openedHybrid || (markerRetired && keyDeleted && !staged && publishedWithClassic == false), "retirement never finished")
            guard !journal else {
                // Only a context this watch can open finishes the import.
                require(!importable, "an openable context did not finish the import")
                require(opened == before, "readers opened over an unfinished import")
                return
            }
            require(!importable && !s.held, "the retained context was never imported")
            require(opened, "the store is whole and readers never opened")
            require(session == .store(imported), "the live session never read the last import")
            require(!s.timer && !WatchReceive.owed(s), "a retry is still scheduled with nothing owed")
        }
    }

    func testEveryOrderOfWatchEventsKeepsReadersOnTheLastAppliedSnapshot() {
        let found = Self.search(from: Watch(), limit: 2_000_000, moves: { $0.moves() }) { world in
            var world = world
            world.check()
            var offline = world
            if offline.violation == nil { offline.settleOffline() }
            if let violation = offline.violation { return violation }
            if world.violation == nil { world.settle() }
            return world.violation
        }
        XCTAssertNil(found.violation)
        // A search that stops early proves nothing.
        XCTAssertGreaterThan(found.worlds, 30_000)
    }

    private func step(_ s: inout WatchReceive.State, _ events: WatchReceive.Event...) -> [WatchReceive.Effect] {
        events.flatMap { WatchReceive.step(&s, $0) }
    }

    /// The local store is readable before activation, even if WCSession never answers.
    /// Only the retained context waits for activation.
    func testReadersOpenOnTheLocalStoreBeforeActivation() {
        var s = WatchReceive.State()
        XCTAssertEqual(step(&s, .launch), [.reconcile(context: false), .activate])
        XCTAssertEqual(step(&s, .reconciled(.settled, ready: true)), [.open])
        XCTAssertEqual(step(&s, .scene(active: true), .subscribed, .retry), [])
        XCTAssertEqual(step(&s, .activated), [.publishKey, .reconcile(context: true)])
        XCTAssertEqual(step(&s, .reconciled(.applied, ready: true)), [.reloadComplications, .refresh])
        XCTAssertEqual(s.readers, .open)
        // The scene's event may also arrive first.
        s = WatchReceive.State()
        XCTAssertEqual(step(&s, .scene(active: true), .launch), [.activate, .reconcile(context: false)])
        XCTAssertEqual(step(&s, .reconciled(.settled, ready: true)), [.open])
        XCTAssertEqual(step(&s, .activated), [.publishKey, .reconcile(context: true)])
    }

    func testLocalReadinessIsRetriedWhileActivationIsPending() {
        var s = WatchReceive.State()
        _ = step(&s, .scene(active: true), .launch)
        XCTAssertEqual(step(&s, .reconciled(.failed, ready: false)), [.fail, .schedule(seconds: 1)])
        XCTAssertEqual(step(&s, .retry), [.reconcile(context: false)])
        XCTAssertEqual(step(&s, .reconciled(.settled, ready: true)), [.open])
        XCTAssertEqual(s.link, .activating)
        XCTAssertFalse(s.timer || WatchReceive.owed(s))
    }

    /// Activation can answer synchronously on a retry or foreground. A local
    /// readiness reply must be consumed before activation starts a retained import.
    func testSynchronousReactivationKeepsAFailedImportOwed() {
        var failed = Watch()
        failed.launched = true
        failed.retained = 1
        failed.contexts = 1
        failed.s.link = .failed
        failed.s.readers = .waiting
        failed.s.sceneActive = true
        failed.s.timer = true
        for event in [WatchReceive.Event.retry, .scene(active: true)] {
            let outcomes = Self.branches(failed) { world, chooser in world.feed(event, &chooser) }
            let unfinished = outcomes.filter { $0.activated && $0.journal }
            XCTAssertFalse(unfinished.isEmpty, "the search did not exercise a partial import")
            for var world in unfinished {
                world.check()
                XCTAssertNil(world.violation)
                XCTAssertTrue(world.s.held, "an unfinished import was forgotten")
                XCTAssertTrue(world.s.timer, "the unfinished import has no retry")
                world.settle()
                XCTAssertNil(world.violation)
            }
        }
    }

    /// An import that fails at launch does not strand the process, and one that fails
    /// after boot is tried again while the scene is active.
    func testAFailedImportIsRetriedWithoutARestart() {
        var s = WatchReceive.State()
        _ = step(&s, .scene(active: true), .launch, .activated)
        XCTAssertEqual(step(&s, .reconciled(.failed, ready: false)), [.fail, .schedule(seconds: 1)])
        XCTAssertEqual(step(&s, .retry), [.reconcile(context: true)])
        XCTAssertEqual(step(&s, .reconciled(.failed, ready: true)), [.open, .schedule(seconds: 2)],
                       "a failed delivery does not hide the last applied store")
        XCTAssertEqual(step(&s, .retry, .reconciled(.applied, ready: true)), [.reconcile(context: true), .reloadComplications])
        XCTAssertFalse(s.timer)

        // After boot: the journal stands, so the session keeps what it read.
        _ = step(&s, .subscribed)
        XCTAssertEqual(step(&s, .context), [.reconcile(context: true)])
        XCTAssertEqual(step(&s, .reconciled(.failed, ready: false)), [.schedule(seconds: 1)])
        XCTAssertEqual(step(&s, .retry, .reconciled(.applied, ready: true)), [.reconcile(context: true), .reloadComplications, .refresh])

        // A scene that left stops the retries; coming back starts again at once.
        _ = step(&s, .context, .reconciled(.failed, ready: false), .scene(active: false))
        XCTAssertEqual(step(&s, .retry), [])
        XCTAssertEqual(step(&s, .scene(active: true)), [.publishKey, .reconcile(context: true)])
    }

    /// An import that lands after the session booted and before it subscribed is
    /// refreshed at subscription, and only then.
    func testAnImportAfterBootRefreshesTheSessionOnceItSubscribes() {
        var s = WatchReceive.State()
        _ = step(&s, .launch, .activated, .reconciled(.settled, ready: true))
        XCTAssertEqual(s.readers, .open)
        var idle = s
        XCTAssertEqual(step(&idle, .subscribed), [], "nothing was imported after boot")
        XCTAssertEqual(step(&s, .context, .reconciled(.applied, ready: true)), [.reconcile(context: true), .reloadComplications])
        XCTAssertEqual(step(&s, .subscribed), [.refresh])
        XCTAssertEqual(step(&s, .subscribed), [], "one import refreshes once")
        XCTAssertEqual(step(&s, .context, .reconciled(.applied, ready: true)), [.reconcile(context: true), .reloadComplications, .refresh])
        // A context this watch already holds changes nothing.
        XCTAssertEqual(step(&s, .context, .reconciled(.settled, ready: true)), [.reconcile(context: true)])
    }

    /// A context the watch refuses, or a session that cannot activate, opens the last
    /// accepted store instead of refusing every launch.
    func testARefusedContextOrAFailedActivationOpensTheLastAcceptedStore() {
        var s = WatchReceive.State()
        _ = step(&s, .launch, .activated)
        XCTAssertEqual(step(&s, .reconciled(.settled, ready: true)), [.open])

        s = WatchReceive.State()
        _ = step(&s, .scene(active: true), .launch)
        XCTAssertEqual(step(&s, .activationFailed), [.reconcile(context: false), .schedule(seconds: 1)])
        XCTAssertEqual(step(&s, .reconciled(.settled, ready: true)), [.open])
        // The activation is tried again, and its context refreshes the open session.
        XCTAssertEqual(step(&s, .retry), [.activate])
        XCTAssertEqual(step(&s, .activated, .reconciled(.applied, ready: true)), [.publishKey, .reconcile(context: true), .reloadComplications])
        XCTAssertTrue(s.refreshOwed)
    }

    /// While an import is unfinished, a context that cannot finish it leaves readers
    /// closed and the retries running; the one that can opens them.
    func testAnUnfinishedImportKeepsReadersClosedUntilAContextFinishesIt() {
        var s = WatchReceive.State()
        _ = step(&s, .scene(active: true), .launch, .activated)
        XCTAssertEqual(step(&s, .reconciled(.settled, ready: false)), [.fail, .schedule(seconds: 1)])
        XCTAssertEqual(s.readers, .waiting)
        XCTAssertEqual(step(&s, .retry, .reconciled(.settled, ready: false)), [.reconcile(context: true), .fail, .schedule(seconds: 2)])
        XCTAssertEqual(step(&s, .context, .reconciled(.applied, ready: true)), [.reconcile(context: true), .reloadComplications, .open])
    }

    /// A publication of the key that WatchConnectivity refuses is tried again while
    /// the scene is active, and readers open without it.
    func testARefusedKeyPublicationIsRetriedAndReadersOpenWithoutIt() {
        var s = WatchReceive.State()
        _ = step(&s, .scene(active: true), .launch, .activated)
        XCTAssertEqual(step(&s, .published(false)), [.schedule(seconds: 1)])
        XCTAssertEqual(step(&s, .reconciled(.settled, ready: true)), [.open], "a refused publication kept readers closed")
        XCTAssertEqual(step(&s, .retry, .published(false)), [.publishKey, .schedule(seconds: 2)])
        XCTAssertEqual(step(&s, .retry, .published(true)), [.publishKey])
        XCTAssertFalse(s.timer || WatchReceive.owed(s))
        XCTAssertEqual(step(&s, .retry), [], "a key the phone holds was published again")

        // A scene that left stops the retries; coming back publishes at once.
        _ = step(&s, .scene(active: false), .scene(active: true), .published(false), .scene(active: false))
        XCTAssertEqual(step(&s, .retry), [])
        XCTAssertEqual(step(&s, .scene(active: true)), [.publishKey])
    }

    // MARK: Watch key/marker/retirement exhaustive check

    /// Drives the production `WatchKeyMachine` (`planReceive`, `planRetire`, `planLoad`)
    /// directly over every reachable interleaving of durable writes, Keychain deletes,
    /// partial failures, process restarts, unflushed `UserDefaults`, Keychain loss,
    /// reinstalls, and old-binary (`origin/main`) rollbacks (both interrupted and completed).
    func testWatchKeyMachineExhaustiveInterleavings() throws {
        enum KeyTag: Hashable {
            case original, rollback(Int)
            var isRollback: Bool { self != .original }
        }
        struct PubF1: Hashable { let id: Int; let tag: KeyTag }
        enum StagedSim: Hashable { case authenticated(Int), malformed }
        struct KeyWorld: Hashable {
            static let uuids = [
                "00000000-0000-0000-0000-000000000001",
                "00000000-0000-0000-0000-000000000002",
                "00000000-0000-0000-0000-000000000003",
                "00000000-0000-0000-0000-000000000004",
                "00000000-0000-0000-0000-000000000005",
            ]
            var fileMarker: WatchKey.Marker?
            var defaultsId: Int?
            /// Unflushed previous `defaultsId` that a crash can restore.
            var unflushedDefaultsId: Int?
            var legacy: KeyTag?
            var scoped1: [Int: KeyTag] = [:]
            var scoped2: Set<Int> = []
            var staged: StagedSim?
            var rejectedFormat2: Int?
            /// Ghost oracle: installation IDs that ever authenticated a format-2 envelope.
            var everOpenedF2: Set<Int> = []
            /// Keys advertised to the phone (by old or new binary).
            var publishedF1: Set<PubF1> = []
            var publishedF2: Set<Int> = []
            /// If the old binary ran last and could open a retained format-1 snapshot,
            /// its `(id, tag)` — cleared once re-upgrade completes or an installation retires.
            var oldBinaryRetained: PubF1?
            var nextId: Int = 1
            var faults: Int = 0
            var rollbacks: Int = 0
            var losses: Int = 0

            static let maxIds = 4, maxFaults = 4, maxRollbacks = 2, maxLosses = 1

            func idIndex(_ uuid: String) -> Int {
                Self.uuids.firstIndex(of: uuid)!
            }

            func observed(format2Available: Bool = true) -> WatchKeyMachine.Observed {
                let mIdx = fileMarker.map { idIndex($0.installation) }
                let stagedState: WatchKeyMachine.Staged = switch staged {
                case let .authenticated(id) where id == mIdx || id == defaultsId:
                    scoped2.contains(id) ? .authentic(Self.uuids[id]) : .unverifiable(Self.uuids[id])
                case .authenticated, .malformed: .invalid
                case nil: .none
                }
                let hasCur1 = mIdx.map { scoped1[$0] != nil } ?? false
                let hasCur2 = mIdx.map { scoped2.contains($0) } ?? false
                var dIdx = defaultsId
                let currentRetired = fileMarker.map {
                    WatchKeyMachine.explicitlyRetired($0, staged: stagedState, hasKey2: hasCur2)
                } ?? false
                if (fileMarker != nil || defaultsId != nil), !currentRetired,
                   let retained = oldBinaryRetained, retained.tag == legacy, retained.id != defaultsId,
                   fileMarker?.history.contains(Self.uuids[retained.id]) != true,
                   !WatchKeyMachine.stagedRetires(stagedState, installation: Self.uuids[retained.id],
                       hasKey2: retained.id == mIdx && hasCur2) {
                    dIdx = retained.id
                }
                let readDefaultsPair = dIdx == mIdx || (dIdx == defaultsId && !hasCur1 && !hasCur2)
                let hasDef1 = readDefaultsPair && (dIdx.map { scoped1[$0] != nil } ?? false)
                let hasDef2 = readDefaultsPair && (dIdx.map { scoped2.contains($0) } ?? false)
                return WatchKeyMachine.Observed(
                    fileMarker: fileMarker,
                    defaultsId: dIdx.map { Self.uuids[$0] },
                    hasLegacy: legacy != nil,
                    hasCurrent1: hasCur1,
                    hasCurrent2: hasCur2,
                    hasDefaultsScoped1: hasDef1,
                    hasDefaultsScoped2: hasDef2,
                    staged: stagedState,
                    format2Available: format2Available)
            }

            var totalKeychainItems: Int {
                (legacy != nil ? 1 : 0) + scoped1.count + scoped2.count
            }

            mutating func applyStep(_ step: WatchKeyMachine.Step) {
                switch step {
                case .deleteAllKeys:
                    legacy = nil
                    scoped1.removeAll()
                    scoped2.removeAll()
                case .deleteScopedKeys:
                    scoped1.removeAll()
                    scoped2.removeAll()
                case let .deleteKey(account):
                    if account == WatchKey.legacy {
                        legacy = nil
                    } else if account.hasPrefix("\(WatchKey.legacy).") {
                        let id = idIndex(String(account.dropFirst(WatchKey.legacy.count + 1)))
                        scoped1.removeValue(forKey: id)
                    } else if account.hasPrefix("recipient2.") {
                        let id = idIndex(String(account.dropFirst("recipient2.".count)))
                        scoped2.remove(id)
                    }
                case let .renameLegacy(to: account):
                    let id = idIndex(String(account.dropFirst(WatchKey.legacy.count + 1)))
                    let tag = legacy!
                    legacy = nil
                    scoped1[id] = tag
                case let .addKey1(account):
                    let id = idIndex(String(account.dropFirst(WatchKey.legacy.count + 1)))
                    scoped1[id] = .original
                case let .addKey2(account):
                    let id = idIndex(String(account.dropFirst("recipient2.".count)))
                    scoped2.insert(id)
                case let .writeMarker(marker):
                    fileMarker = marker
                case .removeDefaultsMarker:
                    unflushedDefaultsId = defaultsId
                    defaultsId = nil
                case .deleteStaged:
                    staged = nil
                }
            }

            func decrypt1Tag(_ source: WatchKeyMachine.Key1Source) -> KeyTag? {
                switch source {
                case .none: nil
                case .legacy: legacy
                case let .scoped(uuid): scoped1[idIndex(uuid)]
                }
            }

            func nextFreshId() -> Int? {
                guard nextId < Self.maxIds else { return nil }
                return nextId
            }

            mutating func consumeFreshId(_ id: Int) {
                if id >= nextId { nextId = id + 1 }
            }
        }

        let uuids = KeyWorld.uuids
        // Reachability witnesses proving the exhaustive search visits every Round 1–6 watch finding.
        var sawR1A2_K1DeleteFailed = false
        var sawR1A3_InterruptedRollbackWithK2 = false
        var sawR2A3_InterruptedRollbackLostK2 = false
        var sawR2A4_CompletedRollbackCleanup = false
        var sawR3A2_InterruptedReplacementAndRollback = false
        var sawR4A2_CompletedRollbackPreserved = false
        var sawR5A1_MarkerWriteFailed = false
        var sawR5A2_InterruptedReplacementKeptK1AndRollback = false
        var sawR5A3_LostScopedKeysThenRollbackPreserved = false
        var sawR6A1_DualFailureAndCrash = false
        var sawR6A3_MatchingUUIDInterruptedRollbackPreserved = false
        var sawR8_A1_PartialDeleteLeavesLegacy = false
        var sawR8_A2_LostK1ThenRollbackPreserved = false
        var sawMalformedStageCleanupOwed = false
        var sawR8_B1_InterruptedUpgradeRollbackKeepsOriginalRetained = false
        var sawUnflushedRollbackPublication = false
        var sawRejectedEnvelopeThenKeyLoss = false

        var starts: [KeyWorld] = []
        // Start 1: pre-upgrade watch (old binary created defaultsId=0, legacy=.original and published it).
        var preUpgrade = KeyWorld()
        preUpgrade.defaultsId = 0
        preUpgrade.legacy = .original
        preUpgrade.publishedF1 = [PubF1(id: 0, tag: .original)]
        preUpgrade.oldBinaryRetained = PubF1(id: 0, tag: .original)
        starts.append(preUpgrade)
        // Start 2: fresh install (no marker, no keys).
        var fresh = KeyWorld()
        fresh.nextId = 0
        starts.append(fresh)

        var seen: Set<KeyWorld> = Set(starts)
        var queue: [KeyWorld] = starts
        var cursor = 0
        let worldLimit = 250_000

        while cursor < queue.count {
            let world = queue[cursor]
            cursor += 1
            if seen.count >= worldLimit {
                XCTFail("WatchKeyMachine search exceeded \(worldLimit) worlds")
                return
            }

            let obs = world.observed()
            let recvPlan = try WatchKeyMachine.planReceive(obs)
            // If `classifyStaged` authenticated a valid staged format-2 envelope for an installation,
            // that installation has opened format 2.
            var authenticatedNow = world.everOpenedF2
            if case let .authentic(uuid) = obs.staged { authenticatedNow.insert(world.idIndex(uuid)) }

            // Witness detection on current durable state.
            if let m = world.fileMarker {
                let mIdx = world.idIndex(m.installation)
                if world.rejectedFormat2 == mIdx, !world.scoped2.contains(mIdx),
                   world.scoped1[mIdx] != nil, !authenticatedNow.contains(mIdx), !m.retired {
                    XCTAssertTrue(recvPlan.candidates.contains { $0.installation == m.installation && $0.decrypt1 == .scoped(m.installation) })
                    sawRejectedEnvelopeThenKeyLoss = true
                }
                // Theorem: once an installation opens format 2, retirement stays explicitly recorded
                // (marker.retired or authentic/unverifiable staged envelope) until container wipe.
                if authenticatedNow.contains(mIdx) {
                    if !WatchKeyMachine.explicitlyRetired(m, staged: obs.staged, hasKey2: obs.hasCurrent2) {
                        XCTFail("W2 durability theorem violated: opened F2 without explicit marker/stage in \(world)")
                        return
                    }
                    if world.scoped1[mIdx] == nil && world.legacy != nil {
                        sawR8_A1_PartialDeleteLeavesLegacy = true
                    }
                    if world.scoped1[mIdx] != nil || world.legacy != nil {
                        if !recvPlan.publishOwed {
                            XCTFail("R7-A1 violated: retired installation with remaining F1 key did not owe cleanup in \(world)")
                            return
                        }
                        if let cand = recvPlan.candidates.first(where: { world.idIndex($0.installation) == mIdx && $0.hasKey2 }) {
                            let acc1: String? = switch cand.stored1 {
                            case .none: nil
                            case .legacy: WatchKey.legacy
                            case let .scoped(u): "\(WatchKey.legacy).\(u)"
                            }
                            let rPlan = WatchKeyMachine.planRetire(
                                installation: cand.installation,
                                markerRetired: cand.markerRetired,
                                account1: acc1,
                                hasLegacy: cand.hasLegacy,
                                history: cand.history)
                            if world.scoped1[mIdx] != nil && !rPlan.deleteAccounts.contains("\(WatchKey.legacy).\(m.installation)") {
                                XCTFail("R7-A1 violated: planRetire omitted scoped K1 in \(world)")
                                return
                            }
                            if world.legacy != nil && !rPlan.deleteAccounts.contains(WatchKey.legacy) {
                                XCTFail("R7-A1 violated: planRetire omitted legacy recipient in \(world)")
                                return
                            }
                        }
                    }
                }
                if authenticatedNow.contains(mIdx) && !m.retired && world.scoped1[mIdx] != nil && world.staged != nil {
                    // Reached the post-crash dual-failure state (R6-A1): marker unretired, K1 still present,
                    // staged format-2 envelope is the sole durable proof across process death.
                    sawR6A1_DualFailureAndCrash = true
                }
                if authenticatedNow.contains(mIdx) && world.legacy?.isRollback == true && world.scoped2.contains(mIdx) {
                    sawR1A3_InterruptedRollbackWithK2 = true
                }
                if authenticatedNow.contains(mIdx) && world.legacy?.isRollback == true && !world.scoped2.contains(mIdx) {
                    sawR2A3_InterruptedRollbackLostK2 = true
                }
                if !authenticatedNow.isEmpty,
                   let d = world.defaultsId, authenticatedNow.contains(d),
                   d != mIdx, world.legacy?.isRollback == true {
                    if world.scoped1[mIdx] != nil && !world.scoped2.contains(mIdx) {
                        sawR5A2_InterruptedReplacementKeptK1AndRollback = true
                    } else if world.scoped1[mIdx] == nil && !world.scoped2.contains(mIdx) {
                        sawR3A2_InterruptedReplacementAndRollback = true
                    }
                }
            }

            if world.fileMarker == nil, let d = world.defaultsId {
                // Marker-Before-Key theorem: an active defaults installation never owns scoped keys without a marker.
                if world.scoped1[d] != nil || world.scoped2.contains(d) {
                    XCTFail("Marker-Before-Key violated: defaultsId \(d) has scoped keys without fileMarker in \(world)")
                    return
                }
            }

            // Invariant R7-A3: an invalid staged file always owes cleanup across receive and load.
            if obs.staged == .invalid {
                if !recvPlan.publishOwed {
                    XCTFail("R7-A3 violated: invalid staged file did not owe cleanup on receive in \(world)")
                    return
                }
                let pendingClean = try WatchKeyMachine.planLoad(obs, freshId: uuids[world.nextFreshId() ?? 4], reconcilePending: true)
                if !pendingClean.steps.contains(.deleteStaged) {
                    XCTFail("R7-A3 violated: planLoad(reconcilePending: true) skipped deleteStaged in \(world)")
                    return
                }
                sawMalformedStageCleanupOwed = true
            }

            // Invariant W1 & W2 on planReceive: NO retired installation may ever expose format 1!
            for c in recvPlan.candidates {
                let cid = world.idIndex(c.installation)
                if authenticatedNow.contains(cid) {
                    if c.decrypt1 != .none || !c.retired {
                        XCTFail("W2 violated: retired id \(cid) exposed decrypt1=\(c.decrypt1) retired=\(c.retired) in \(world)")
                        return
                    }
                }
                if c.retired && c.decrypt1 != .none {
                    XCTFail("W1/W2 violated: retired candidate exposed decrypt1 in \(world)")
                    return
                }
                if c.decrypt1 != .none && world.decrypt1Tag(c.decrypt1) == nil {
                    XCTFail("decrypt1 points to absent key in \(world)")
                    return
                }
                if c.hasKey2 && !world.scoped2.contains(cid) {
                    XCTFail("hasKey2 without K2 in \(world)")
                    return
                }
            }

            let worldRetainedEligible: Bool = {
                guard let ret = world.oldBinaryRetained, world.scoped1[ret.id] == ret.tag || world.legacy == ret.tag else { return false }
                let currentRetired: Bool = {
                    guard let m = world.fileMarker else { return false }
                    let mIdx = world.idIndex(m.installation)
                    if m.retired || authenticatedNow.contains(mIdx) { return true }
                    if case let .unverifiable(uuid) = obs.staged, uuid == m.installation, !world.scoped2.contains(mIdx) { return true }
                    return false
                }()
                let historyBlocks = world.fileMarker?.history.contains(uuids[ret.id]) ?? false
                return !currentRetired && !authenticatedNow.contains(ret.id) && !historyBlocks
            }()

            // Invariant: Retained format-1 preservation across upgrade and unretired rollback
            // (covers R4-A2, R5-A3, R6-A3, R7-A2, and R7-B1).
            if let ret = world.oldBinaryRetained, worldRetainedEligible {
                do {
                    // Simulate WatchReceiver's `.activated` sequence:
                    // 1. `.publishKey` with `reconcilePending: true`
                    // 2. `.reconcile` decrypting `ret`
                    // 3. Follow-up `.publishKey` with `reconcilePending: false`
                    var sim = world
                    let freshId = sim.nextFreshId() ?? 4
                    let firstLoad = try WatchKeyMachine.planLoad(sim.observed(), freshId: uuids[freshId], reconcilePending: true)
                    for step in firstLoad.steps { sim.applyStep(step) }
                    let afterFirst = try WatchKeyMachine.planReceive(sim.observed())
                    let opened = afterFirst.candidates.contains { c in
                        sim.idIndex(c.installation) == ret.id && !c.retired && sim.decrypt1Tag(c.decrypt1) == ret.tag
                    }
                    if !opened {
                        XCTFail("Retained format-1 snapshot \(ret) lost on re-upgrade from \(world)")
                        return
                    }
                    if let m = world.fileMarker {
                        let mIdx = world.idIndex(m.installation)
                        if ret.id != mIdx && world.scoped1[mIdx] != nil {
                            sawR4A2_CompletedRollbackPreserved = true
                        }
                        if ret.id != mIdx && world.scoped1[mIdx] == nil && world.scoped2.contains(mIdx) {
                            sawR8_A2_LostK1ThenRollbackPreserved = true
                        }
                        if ret.id != mIdx && world.scoped1[mIdx] == nil && !world.scoped2.contains(mIdx) {
                            sawR5A3_LostScopedKeysThenRollbackPreserved = true
                        }
                        if ret.id == mIdx && ret.tag.isRollback && world.scoped1[mIdx] != nil {
                            sawR6A3_MatchingUUIDInterruptedRollbackPreserved = true
                        }
                        if ret.id == mIdx && ret.tag == .original,
                           let d = world.defaultsId, d != mIdx, world.legacy?.isRollback == true,
                           world.scoped1[mIdx] == .original, !world.scoped2.contains(mIdx) {
                            sawR8_B1_InterruptedUpgradeRollbackKeepsOriginalRetained = true
                        }
                    }
                    // Follow-up `.publishKey` after reconciliation must clean Keychain to <= 2 items.
                    let secondLoad = try WatchKeyMachine.planLoad(sim.observed(), freshId: uuids[freshId], reconcilePending: false)
                    for step in secondLoad.steps { sim.applyStep(step) }
                    if ret.tag == world.legacy, let m = world.fileMarker, ret.id != world.idIndex(m.installation),
                       obs.defaultsId == uuids[ret.id], world.scoped1[ret.id] == nil, !world.scoped2.contains(ret.id) {
                        XCTAssertEqual(secondLoad.result.installation, uuids[ret.id])
                        XCTAssertEqual(sim.decrypt1Tag(secondLoad.result.key1Source), ret.tag)
                        if world.defaultsId != ret.id { sawUnflushedRollbackPublication = true }
                    }
                    if sim.totalKeychainItems > 2 {
                        XCTFail("R2-A4 violated after rollback cleanup: \(sim)")
                        return
                    }
                    if world.fileMarker != nil && world.legacy?.isRollback == true {
                        sawR2A4_CompletedRollbackCleanup = true
                    }
                }
            }

            // Invariant W5 & W1 & W4 (Liveness/Recovery): from EVERY reachable state,
            // clean `planLoad(reconcilePending: false)` converges cleanly with <= 2 Keychain items,
            // no leftover staged/defaults, and never publishes K1 for any retired ID.
            do {
                var clean = world
                let fallbackFresh = clean.nextFreshId() ?? 4
                let loadPlan = try WatchKeyMachine.planLoad(clean.observed(), freshId: uuids[fallbackFresh], reconcilePending: false)
                for step in loadPlan.steps {
                    switch step {
                    case let .addKey1(acc):
                        let aid = clean.idIndex(String(acc.dropFirst(WatchKey.legacy.count + 1)))
                        if authenticatedNow.contains(aid) || clean.scoped2.contains(aid) {
                            XCTFail("W1 violated: load added K1 for \(aid) from \(world)")
                            return
                        }
                        if clean.fileMarker?.installation != uuids[aid] {
                            XCTFail("Marker-Before-Key violated on addKey1(\(acc)) from \(world)")
                            return
                        }
                    case let .addKey2(acc):
                        let aid = clean.idIndex(String(acc.dropFirst("recipient2.".count)))
                        if clean.fileMarker?.installation != uuids[aid] {
                            XCTFail("Marker-Before-Key violated on addKey2(\(acc)) from \(world)")
                            return
                        }
                    case let .renameLegacy(to: acc):
                        let aid = clean.idIndex(String(acc.dropFirst(WatchKey.legacy.count + 1)))
                        if clean.fileMarker?.installation != uuids[aid] {
                            XCTFail("Marker-Before-Key violated on renameLegacy(\(acc)) from \(world)")
                            return
                        }
                    default: break
                    }
                    clean.applyStep(step)
                }
                let pubId = clean.idIndex(loadPlan.result.installation)
                if authenticatedNow.contains(pubId) {
                    if loadPlan.result.key1Source != .none || !loadPlan.result.retired || clean.scoped1[pubId] != nil {
                        XCTFail("W1/W4 violated: published K1 for retired \(pubId) from \(world)")
                        return
                    }
                }
                if (loadPlan.result.key1Source != .none) != (clean.decrypt1Tag(loadPlan.result.key1Source) != nil)
                    || loadPlan.result.hasKey2 != clean.scoped2.contains(pubId)
                    || clean.totalKeychainItems > 2
                    || clean.staged != nil
                    || clean.defaultsId != nil {
                    XCTFail("W4/W5/bound violated after clean load from \(world) -> \(clean)")
                    return
                }
            }

            func enqueue(_ next: KeyWorld) {
                if seen.insert(next).inserted { queue.append(next) }
            }

            // Move 1: New binary `load` (`publishKey`), both full and interrupted after each prefix.
            if let freshIdx = world.nextFreshId() {
                let loadPlan = try WatchKeyMachine.planLoad(obs, freshId: uuids[freshIdx], reconcilePending: false)
                let usesFresh = loadPlan.result.installation == uuids[freshIdx]
                if loadPlan.completingRetirement {
                    // Both marker write and key deletes are attempted independently.
                    let hasMarkerStep = loadPlan.steps.contains { if case .writeMarker = $0 { return true }; return false }
                    let deleteSteps = loadPlan.steps.compactMap { s -> String? in if case let .deleteKey(a) = s { return a }; return nil }
                    // Full completion:
                    var full = world
                    full.everOpenedF2 = authenticatedNow
                    for s in loadPlan.steps { full.applyStep(s) }
                    full.unflushedDefaultsId = nil
                    full.oldBinaryRetained = nil
                    full.publishedF2.insert(full.idIndex(loadPlan.result.installation))
                    enqueue(full)
                    // Partial failures (within fault budget):
                    if world.faults < KeyWorld.maxFaults && (hasMarkerStep || !deleteSteps.isEmpty) {
                        if hasMarkerStep && !deleteSteps.isEmpty {
                            // Marker fails, deletes succeed:
                            var mFail = world
                            mFail.everOpenedF2 = authenticatedNow
                            mFail.oldBinaryRetained = nil
                            mFail.faults += 1
                            for a in deleteSteps { mFail.applyStep(.deleteKey(a)) }
                            enqueue(mFail)
                            // Marker succeeds, delete fails:
                            var dFail = world
                            dFail.everOpenedF2 = authenticatedNow
                            dFail.oldBinaryRetained = nil
                            dFail.faults += 1
                            for s in loadPlan.steps { if case .writeMarker = s { dFail.applyStep(s) } }
                            enqueue(dFail)
                        }
                        if deleteSteps.count > 1 {
                            // First delete succeeds (scoped K1), second delete fails (legacy recipient) (R7-A1):
                            var partialDel = world
                            partialDel.everOpenedF2 = authenticatedNow
                            partialDel.oldBinaryRetained = nil
                            partialDel.faults += 1
                            for s in loadPlan.steps { if case .writeMarker = s { partialDel.applyStep(s) } }
                            partialDel.applyStep(.deleteKey(deleteSteps[0]))
                            enqueue(partialDel)
                        }
                    }
                } else {
                    // Complete `load`:
                    var full = world
                    for s in loadPlan.steps { full.applyStep(s) }
                    if usesFresh { full.consumeFreshId(freshIdx) }
                    let pubId = full.idIndex(loadPlan.result.installation)
                    if let tag = full.decrypt1Tag(loadPlan.result.key1Source) {
                        full.publishedF1.insert(PubF1(id: pubId, tag: tag))
                    }
                    if loadPlan.result.hasKey2 { full.publishedF2.insert(pubId) }
                    full.oldBinaryRetained = nil
                    // Also allow crash where `removeDefaultsMarker` did NOT flush to disk!
                    if full.unflushedDefaultsId != nil && world.faults < KeyWorld.maxFaults {
                        var unflushed = full
                        unflushed.faults += 1
                        unflushed.defaultsId = unflushed.unflushedDefaultsId
                        unflushed.unflushedDefaultsId = nil
                        enqueue(unflushed)
                    }
                    full.unflushedDefaultsId = nil
                    enqueue(full)

                    // Partial prefixes (failure/crash after each durable step):
                    if world.faults < KeyWorld.maxFaults {
                        for pending in [false, true] {
                            let plan = pending
                                ? try WatchKeyMachine.planLoad(obs, freshId: uuids[freshIdx], reconcilePending: true)
                                : loadPlan
                            guard !plan.completingRetirement, !plan.steps.isEmpty else { continue }
                            var prefix = world
                            prefix.faults += 1
                            if plan.result.installation == uuids[freshIdx] { prefix.consumeFreshId(freshIdx) }
                            for i in 0..<(plan.steps.count - 1) {
                                prefix.applyStep(plan.steps[i])
                                var crashed = prefix
                                // A crash during pre-reconcile `load` leaves an eligible retained snapshot un-reconciled (R7-B1).
                                if !pending || !worldRetainedEligible { crashed.oldBinaryRetained = nil }
                                if crashed.unflushedDefaultsId != nil {
                                    var reverted = crashed
                                    reverted.defaultsId = reverted.unflushedDefaultsId
                                    reverted.unflushedDefaultsId = nil
                                    enqueue(reverted)
                                }
                                crashed.unflushedDefaultsId = nil
                                enqueue(crashed)
                            }
                        }
                    }
                }
            }

            // Move 2: Receive a valid format-2 envelope for any published F2 key.
            for pubId in world.publishedF2 {
                if let cand = recvPlan.candidates.first(where: { world.idIndex($0.installation) == pubId && $0.hasKey2 }) {
                    let needsRetire = !cand.markerRetired || cand.stored1 != .none || cand.hasLegacy || cand.hasStaged
                    if needsRetire {
                        var stagedWorld = world
                        if !cand.explicitlyRetired {
                            stagedWorld.staged = .authenticated(pubId)
                        }
                        stagedWorld.everOpenedF2.insert(pubId)
                        stagedWorld.oldBinaryRetained = nil
                        if !cand.explicitlyRetired, stagedWorld.faults < KeyWorld.maxFaults {
                            var crash = stagedWorld
                            crash.faults += 1
                            enqueue(crash)
                        }
                        let acc1: String? = switch cand.stored1 {
                        case .none: nil
                        case .legacy: WatchKey.legacy
                        case let .scoped(u): "\(WatchKey.legacy).\(u)"
                        }
                        let rPlan = WatchKeyMachine.planRetire(
                            installation: cand.installation,
                            markerRetired: cand.markerRetired,
                            account1: acc1,
                            hasLegacy: cand.hasLegacy,
                            history: cand.history)
                        // Outcome 1: complete retirement (marker + all deletes + delete staged).
                        var done = stagedWorld
                        if let m = rPlan.writeMarker { done.applyStep(.writeMarker(m)) }
                        for a in rPlan.deleteAccounts { done.applyStep(.deleteKey(a)) }
                        if rPlan.removeDefaults { done.applyStep(.removeDefaultsMarker) }
                        done.applyStep(.deleteStaged)
                        if done.unflushedDefaultsId != nil && done.faults < KeyWorld.maxFaults {
                            var unflushed = done
                            unflushed.faults += 1
                            unflushed.defaultsId = unflushed.unflushedDefaultsId
                            unflushed.unflushedDefaultsId = nil
                            enqueue(unflushed)
                        }
                        done.unflushedDefaultsId = nil
                        enqueue(done)

                        // Outcomes 2–4: partial/dual retirement failures (within fault budget).
                        if stagedWorld.faults < KeyWorld.maxFaults {
                            if rPlan.writeMarker != nil && !rPlan.deleteAccounts.isEmpty {
                                // Marker write succeeds, K1 delete fails (R1-A2/R2-A1/R3-A1/R4-A1):
                                var delFail = stagedWorld
                                delFail.faults += 1
                                delFail.applyStep(.writeMarker(rPlan.writeMarker!))
                                sawR1A2_K1DeleteFailed = true
                                enqueue(delFail)
                                // Marker write fails, K1 delete succeeds (R5-A1):
                                var mkFail = stagedWorld
                                mkFail.faults += 1
                                for a in rPlan.deleteAccounts { mkFail.applyStep(.deleteKey(a)) }
                                sawR5A1_MarkerWriteFailed = true
                                enqueue(mkFail)
                                // BOTH marker write AND K1 delete fail + process restart (R6-A1):
                                var bothFail = stagedWorld
                                bothFail.faults += 1
                                enqueue(bothFail)
                            }
                            if rPlan.deleteAccounts.count > 1 {
                                // First delete succeeds (scoped K1), second delete fails (legacy recipient) (R7-A1):
                                var partialDel = stagedWorld
                                partialDel.faults += 1
                                if let m = rPlan.writeMarker { partialDel.applyStep(.writeMarker(m)) }
                                partialDel.applyStep(.deleteKey(rPlan.deleteAccounts[0]))
                                enqueue(partialDel)
                            }
                        }
                    }
                }
            }

            // Move 3: Tampered format-2 envelope for current unretired installation (W3/W5).
            if world.faults < KeyWorld.maxFaults, world.staged == nil, world.rejectedFormat2 == nil,
               let cand = recvPlan.candidates.first(where: { !$0.retired && $0.hasKey2 }) {
                var rejected = world
                rejected.faults += 1
                rejected.rejectedFormat2 = world.idIndex(cand.installation)
                enqueue(rejected)

                var malformedFile = world
                malformedFile.faults += 1
                malformedFile.staged = .malformed
                enqueue(malformedFile)
            }

            // Move 4: Old binary (`origin/main`'s exact `Key.swift`) rollback!
            if world.rollbacks < KeyWorld.maxRollbacks {
                if let d = world.defaultsId, let leg = world.legacy {
                    // Case Old-Hit: old binary announces (d, leg) and phone delivers E1(d, leg).
                    var hit = world
                    hit.rollbacks += 1
                    let pub = PubF1(id: d, tag: leg)
                    hit.publishedF1.insert(pub)
                    hit.oldBinaryRetained = pub
                    enqueue(hit)
                } else {
                    // Every old launch that publishes consumes a rollback slot.
                    let rollbackKey = KeyTag.rollback(world.rollbacks)
                    // Step A (Interrupted rollback): adds `recipient = .rollback`, leaves `defaultsId` unchanged!
                    if world.faults < KeyWorld.maxFaults {
                        var interrupted = world
                        interrupted.faults += 1
                        interrupted.legacy = rollbackKey
                        if let d = interrupted.defaultsId {
                            // If old binary launches again before re-upgrade, it hits Old-Hit on (d, .rollback)!
                            var thenHit = interrupted
                            thenHit.rollbacks += 1
                            let pub = PubF1(id: d, tag: rollbackKey)
                            thenHit.publishedF1.insert(pub)
                            thenHit.oldBinaryRetained = pub
                            enqueue(thenHit)
                        }
                        enqueue(interrupted)
                    }
                    // Step B (Completed rollback): adds `recipient = .rollback` and sets `defaultsId = freshId`.
                    if let freshIdx = world.nextFreshId() {
                        var completed = world
                        completed.rollbacks += 1
                        completed.consumeFreshId(freshIdx)
                        completed.legacy = rollbackKey
                        completed.defaultsId = freshIdx
                        let pub = PubF1(id: freshIdx, tag: rollbackKey)
                        completed.publishedF1.insert(pub)
                        if worldRetainedEligible {
                            // Phone may still hold the pre-rollback retained snapshot in WCSession (R7-B1).
                            var keepingRetained = completed
                            keepingRetained.oldBinaryRetained = world.oldBinaryRetained
                            enqueue(keepingRetained)
                        }
                        completed.oldBinaryRetained = pub
                        enqueue(completed)
                        if world.fileMarker != nil, world.faults < KeyWorld.maxFaults {
                            var crash = completed
                            crash.faults += 1
                            crash.defaultsId = world.defaultsId
                            enqueue(crash)
                        }
                    }
                }
            }

            // Move 5: Keychain loss (K1 alone, K2 alone, or all scoped keys of current installation).
            if world.losses < KeyWorld.maxLosses, let m = world.fileMarker {
                let mIdx = world.idIndex(m.installation)
                if let tag1 = world.scoped1[mIdx] {
                    var lostK1 = world
                    lostK1.losses += 1
                    lostK1.scoped1.removeValue(forKey: mIdx)
                    if lostK1.oldBinaryRetained == PubF1(id: mIdx, tag: tag1),
                       !(lostK1.defaultsId == mIdx && lostK1.legacy == tag1) {
                        lostK1.oldBinaryRetained = nil
                    }
                    enqueue(lostK1)
                }
                if world.scoped2.contains(mIdx) {
                    var lostK2 = world
                    lostK2.losses += 1
                    lostK2.scoped2.remove(mIdx)
                    enqueue(lostK2)
                }
                if world.scoped1[mIdx] != nil || world.scoped2.contains(mIdx) {
                    var lostAll = world
                    lostAll.losses += 1
                    if let tag1 = lostAll.scoped1.removeValue(forKey: mIdx),
                       lostAll.oldBinaryRetained == PubF1(id: mIdx, tag: tag1),
                       !(lostAll.defaultsId == mIdx && lostAll.legacy == tag1) {
                        lostAll.oldBinaryRetained = nil
                    }
                    lostAll.scoped2.remove(mIdx)
                    enqueue(lostAll)
                }
            }

            // Move 6: Watch app reinstall (clears container files & defaults, keeps Keychain items).
            if world.losses < KeyWorld.maxLosses && (world.fileMarker != nil || world.defaultsId != nil || world.staged != nil) {
                var reinstalled = world
                reinstalled.losses += 1
                reinstalled.fileMarker = nil
                reinstalled.defaultsId = nil
                reinstalled.unflushedDefaultsId = nil
                reinstalled.staged = nil
                reinstalled.rejectedFormat2 = nil
                reinstalled.oldBinaryRetained = nil
                enqueue(reinstalled)
            }
        }

        XCTAssertGreaterThan(seen.count, 5_000, "exhaustive WatchKeyMachine search visited too few worlds: \(seen.count)")
        XCTAssertTrue(sawR1A2_K1DeleteFailed, "search did not reach R1-A2/R2-A1/R3-A1/R4-A1 (K1 delete failed)")
        XCTAssertTrue(sawR1A3_InterruptedRollbackWithK2, "search did not reach R1-A3 (interrupted rollback with K2)")
        XCTAssertTrue(sawR2A3_InterruptedRollbackLostK2, "search did not reach R2-A3 (interrupted rollback after K2 loss)")
        XCTAssertTrue(sawR2A4_CompletedRollbackCleanup, "search did not reach R2-A4 (completed rollback Keychain cleanup)")
        XCTAssertTrue(sawR3A2_InterruptedReplacementAndRollback, "search did not reach R3-A2 (interrupted replacement + rollback)")
        XCTAssertTrue(sawR4A2_CompletedRollbackPreserved, "search did not reach R4-A2 (completed rollback snapshot preservation)")
        XCTAssertTrue(sawR5A1_MarkerWriteFailed, "search did not reach R5-A1 (marker write failed during retirement)")
        XCTAssertTrue(sawR5A2_InterruptedReplacementKeptK1AndRollback, "search did not reach R5-A2 (interrupted replacement kept K1 + rollback)")
        XCTAssertTrue(sawR5A3_LostScopedKeysThenRollbackPreserved, "search did not reach R5-A3 (lost scoped keys + rollback snapshot)")
        XCTAssertTrue(sawR6A1_DualFailureAndCrash, "search did not reach R6-A1 (dual retirement failure + restart)")
        XCTAssertTrue(sawR6A3_MatchingUUIDInterruptedRollbackPreserved, "search did not reach R6-A3 (matching-UUID interrupted rollback snapshot)")
        XCTAssertTrue(sawR8_A1_PartialDeleteLeavesLegacy, "search did not reach R7-A1 (partial retirement delete leaves legacy recipient)")
        XCTAssertTrue(sawR8_A2_LostK1ThenRollbackPreserved, "search did not reach R7-A2 (lost K1 alone + distinct rollback snapshot)")
        XCTAssertTrue(sawMalformedStageCleanupOwed, "search did not reach cleanup of a malformed staged file")
        XCTAssertTrue(sawR8_B1_InterruptedUpgradeRollbackKeepsOriginalRetained, "search did not reach R7-B1 (interrupted upgrade + completed rollback keeps original snapshot)")
        XCTAssertTrue(sawUnflushedRollbackPublication, "search did not reach a rollback publication before its defaults flushed")
        XCTAssertTrue(sawRejectedEnvelopeThenKeyLoss, "search did not reach X-Wing key loss after rejecting an envelope")
    }

    // MARK: The phone

    struct Phone: Hashable {
        var s = WatchSend.State()
        var activating = false
        var activated = false
        /// A paired watch has announced its key.
        var watch = false
        /// The store's version, and whether its selected values exceed the transport.
        var content = 0
        var oversized = false
        /// The revision the store has spent.
        var spent = 0
        /// The content each handed revision carried, by revision.
        var handed: [Int] = []
        /// The content the current watch was handed.
        var delivered: Int? = 0
        /// The refusal was reported, and nothing has been handed over since.
        var reported = false
        var observers = 0
        var changes = 0
        var faults = 0
        var restarts = 0
        var violation: String?

        static let contentLimit = 3, changeLimit = 3, faultLimit = 3, restartLimit = 1

        mutating func require(_ condition: Bool, _ message: @autoclosure () -> String) {
            if !condition, violation == nil { violation = message() }
        }

        mutating func feed(_ event: WatchSend.Event, _ chooser: inout Chooser) {
            var state = s
            WatchSend.run(&state, event) { effect in
                switch effect {
                case .observeForeground:
                    observers += 1
                    require(observers == 1, "a second foreground observer was registered")
                case .activate:
                    require(!activating, "activated twice at once")
                    activating = true; activated = false
                case .enqueue: break
                case .submit:
                    require(activated, "a send began before activation")
                    guard watch else { return .submitted(.refused(.noWatch)) }
                    // Measured before any revision is spent.
                    guard !oversized else { return .submitted(.refused(.oversized)) }
                    switch chooser.pick(faults < Self.faultLimit ? 3 : 1) {
                    case 0:
                        spent += 1; handed.append(content); delivered = content; reported = false
                        return .submitted(.accepted)
                    case 1:
                        // The store failed before the reserve.
                        faults += 1
                        return .submitted(.failed)
                    default:
                        // WatchConnectivity threw: the reserved revision is released.
                        faults += 1
                        return .submitted(.failed)
                    }
                case let .report(refusal):
                    require(refusal == .oversized && oversized, "a refusal was reported that did not happen")
                    require(!reported, "one refusal was reported twice")
                    reported = true
                case .schedule: break
                }
                return nil
            }
            s = state
        }

        func moves() -> [Phone] {
            var all: [Phone] = []
            func move(_ body: @escaping (inout Phone, inout Chooser) -> Void) {
                all += WatchSyncProtocolTests.branches(self, body)
            }
            if content < Self.contentLimit {
                for oversized in [false, true] {
                    move { p, c in p.content += 1; p.oversized = oversized; p.feed(.changed, &c) }
                }
            }
            // First pixel in a process that has sent nothing yet.
            if !s.observing { move { p, c in p.feed(.changed, &c) } }
            move { p, c in p.feed(.foreground, &c) }
            if activating {
                move { p, c in p.activating = false; p.activated = true; p.feed(.activated, &c) }
                if faults < Self.faultLimit {
                    move { p, c in p.activating = false; p.faults += 1; p.feed(.activationFailed, &c) }
                }
            }
            if changes < Self.changeLimit {
                // The watch announces a key, or is unpaired.
                move { p, c in p.changes += 1; p.watch.toggle(); p.delivered = nil; p.feed(.peer, &c) }
                if activated {
                    // The person switched watches: WCSession deactivated.
                    move { p, c in p.changes += 1; p.watch = false; p.delivered = nil; p.feed(.deactivated, &c) }
                }
            }
            if s.queued { move { p, c in p.feed(.send, &c) } }
            if s.timer { move { p, c in p.feed(.retry, &c) } }
            if restarts < Self.restartLimit {
                // The process ends. The store, its spent revisions and the watch outlive it.
                move { p, _ in
                    (p.s, p.activating, p.activated, p.observers) = (WatchSend.State(), false, false, 0)
                    (p.reported, p.restarts) = (false, p.restarts + 1)
                }
            }
            return all
        }

        /// The newest content reached the current watch, or was reported as too large.
        var current: Bool { delivered == content || (oversized && reported) }

        mutating func check() {
            require(activating == (s.link == .activating), "the link disagrees with WCSession")
            require(spent == handed.count, "a revision was spent on a send that never left")
            require(handed == handed.sorted(), "a later revision carried older values")
            // A process owes nothing before its first pixel.
            require(!s.observing || current || s.owed, "a change was forgotten before it was sent")
            if s.owed {
                switch s.link {
                case .active: require(s.queued || s.timer || s.noWatch, "an owed send is neither queued nor scheduled")
                case .failed: require(s.timer, "a failed activation has no retry scheduled")
                case .idle: require(false, "a send is owed and nothing started")
                case .activating: break
                }
            }
        }

        /// With a watch present and no more faults, the newest values are handed over.
        mutating func settle() {
            var chooser = Chooser(script: Array(repeating: 0, count: 64))
            faults = Self.faultLimit
            if !watch { watch = true; delivered = nil; feed(.peer, &chooser) }
            for _ in 0..<32 {
                if activating { activating = false; activated = true; feed(.activated, &chooser) }
                else if s.queued { feed(.send, &chooser) }
                else if s.timer { feed(.retry, &chooser) }
                else { break }
            }
            require(spent == handed.count, "a revision was spent on a send that never left")
            // Before first pixel nothing has asked for a send.
            guard s.observing else { return }
            require(current, "the newest values never left and no refusal was reported")
            require(!s.owed && !s.queued && !s.timer, "work is still owed with nothing to send")
        }
    }

    func testEveryOrderOfPhoneEventsSendsTheNewestValuesOrReportsWhy() {
        let found = Self.search(from: Phone(), limit: 2_000_000, moves: { $0.moves() }) { world in
            var world = world
            world.check()
            if world.violation == nil { world.settle() }
            return world.violation
        }
        XCTAssertNil(found.violation)
        XCTAssertGreaterThan(found.worlds, 100_000)
    }

    private func step(_ s: inout WatchSend.State, _ events: WatchSend.Event...) -> [WatchSend.Effect] {
        events.flatMap { WatchSend.step(&s, $0) }
    }

    /// Every node's redraw asks for a send. Changes that arrive before the queued
    /// send's turn share one snapshot, and a later change sends again.
    func testChangesBeforeASendShareOneSnapshot() {
        var s = WatchSend.State()
        XCTAssertEqual(step(&s, .changed), [.observeForeground, .activate])
        XCTAssertEqual(step(&s, .changed, .changed), [], "nothing is sent before activation")
        XCTAssertEqual(step(&s, .activated), [.enqueue])
        XCTAssertEqual((0..<20).flatMap { _ in step(&s, .changed) }, [])
        XCTAssertEqual(step(&s, .send), [.submit])
        XCTAssertEqual(step(&s, .submitted(.accepted), .send, .foreground), [], "nothing changed since the accepted send")
        XCTAssertEqual(step(&s, .changed), [.enqueue])
    }

    /// A send WatchConnectivity refuses is tried again without another edit, and
    /// values that cannot fit are reported once, not retried.
    func testAFailedSendIsRetriedAndAnOversizedOneReported() {
        var s = WatchSend.State()
        _ = step(&s, .changed, .activated, .send)
        XCTAssertEqual(step(&s, .submitted(.failed)), [.schedule(seconds: 1)])
        XCTAssertTrue(s.owed)
        XCTAssertEqual(step(&s, .retry, .send), [.enqueue, .submit])
        XCTAssertEqual(step(&s, .submitted(.failed)), [.schedule(seconds: 2)])
        XCTAssertEqual(step(&s, .retry, .send, .submitted(.accepted)), [.enqueue, .submit])
        XCTAssertFalse(s.owed || s.timer)

        _ = step(&s, .changed, .send)
        XCTAssertEqual(step(&s, .submitted(.refused(.oversized))), [.report(.oversized)])
        XCTAssertEqual(step(&s, .foreground, .retry), [], "the same values cannot fit")
        // The next change may fit. Until one does, the refusal is not reported again.
        XCTAssertEqual(step(&s, .changed, .send), [.enqueue, .submit])
        XCTAssertEqual(step(&s, .submitted(.refused(.oversized))), [])
        XCTAssertEqual(step(&s, .changed, .send, .submitted(.accepted)), [.enqueue, .submit])
        XCTAssertEqual(step(&s, .changed, .send, .submitted(.refused(.oversized))), [.enqueue, .submit, .report(.oversized)])
        // A watch that announces its key is sent what an earlier submit could not.
        _ = step(&s, .changed, .send)
        XCTAssertEqual(step(&s, .submitted(.refused(.noWatch))), [])
        XCTAssertEqual(step(&s, .peer, .send), [.enqueue, .submit])
    }

    /// The foreground observer is registered once, however many activations fail.
    func testOneForegroundObserverSurvivesFailedActivations() {
        var s = WatchSend.State()
        var effects = step(&s, .changed)
        for _ in 0..<5 {
            effects += step(&s, .activationFailed, .changed, .retry, .foreground)
        }
        XCTAssertEqual(effects.filter { $0 == .observeForeground }.count, 1)
        XCTAssertEqual(effects.filter { $0 == .activate }.count, 6, "each failure is followed by one new activation")
        // A switched watch activates again and is owed the values.
        _ = step(&s, .activated, .send, .submitted(.accepted))
        XCTAssertEqual(step(&s, .deactivated), [.activate])
        XCTAssertEqual(step(&s, .activated), [.enqueue])
    }
}
