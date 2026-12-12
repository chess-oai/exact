// The adapters perform `WatchReceive`'s and `WatchSend`'s effects and decide nothing.
// Each is used on one serial queue. Its ports are the I/O: WCSession and the store in
// the app, fakes in a test.
import Foundation

final class WatchReceiver {
    struct Ports {
        /// Start activating. An answer known at once is returned; otherwise it is fed later.
        var activate: () -> WatchReceive.Event?
        /// WCSession's retained snapshot, readable once activation completed.
        var retained: () -> Data?
        var store: () throws -> WatchStore
        var readKeys: (WatchEnvelope) throws -> WatchKey.ReceiveState
        var stage: (Data) throws -> Void
        var retire: (WatchKey) -> WatchKey.Retirement
        var provision: (_ reconcilePending: Bool, _ retained: () -> WatchEnvelope?) throws -> (key: WatchKey, deferred: Bool)
        /// Success opens readers, once. A failure leaves the caller waiting for it.
        var open: (Result<Void, Error>) -> Void
        var refresh: () -> Void
        var reloadComplications: () -> Void
        /// Whether WatchConnectivity took the key for the phone (or refused transiently / permanently).
        var publish: ([String: Any]) -> WatchReceive.PublishResult
        var schedule: (_ seconds: Int, _ work: @escaping () -> Void) -> Void
    }
    private(set) var state = WatchReceive.State()
    private var deferredCleanup = false
    private let ports: Ports
    init(ports: Ports) { self.ports = ports }

    func feed(_ event: WatchReceive.Event) {
        // Reconciliation and its publication must agree on which legacy recipient proved its key.
        var retained: Data??
        func retainedSnapshot() -> Data? {
            if let retained { return retained }
            let snapshot = ports.retained()
            retained = .some(snapshot)
            return snapshot
        }
        WatchReceive.run(&state, event) { effect, held in
            switch effect {
            case .activate: return ports.activate()
            case let .reconcile(context):
                let (outcome, ready, retired) = reconcile(context: context, retained: retainedSnapshot)
                return .reconciled(outcome, ready: ready, retired: retired)
            case .open: ports.open(.success(()))
            case .fail: ports.open(.failure(WatchEnvelope.Failure.unavailable))
            case .refresh: ports.refresh()
            case .reloadComplications: ports.reloadComplications()
            // A Keychain that refuses the key now may release it later.
            case .publishKey:
                guard let loaded = try? ports.provision(held, { retainedSnapshot().flatMap(WatchEnvelope.decode) }) else {
                    return .published(false)
                }
                deferredCleanup = loaded.deferred
                let result = (try? loaded.key.context()).map(ports.publish) ?? .retryable
                return .published(result == .published, permanent: result == .permanent)
            case let .schedule(seconds): ports.schedule(seconds) { [weak self] in self?.feed(.retry) }
            }
            return nil
        }
    }

    private func reconcile(context: Bool, retained: () -> Data?) -> (WatchReceive.Outcome, Bool, Bool) {
        do {
            let store = try ports.store()
            var result: (WatchReceive.Outcome, retired: Bool) = (.settled, false)
            if context, let data = retained() {
                result = try store.receive(
                    data,
                    read: ports.readKeys,
                    stage: ports.stage,
                    retire: ports.retire)
            }
            let republish = result.retired || (context && result.0 != .failed && deferredCleanup)
            return (result.0, store.ready(), republish)
        } catch { return (.failed, false, false) }
    }
}

final class WatchSender {
    struct Ports {
        var observeForeground: () -> Void
        /// Start activating. An answer known at once is returned; otherwise it is fed later.
        var activate: () -> WatchSend.Event?
        /// Run `work` in a later turn of the queue.
        var enqueue: (_ work: @escaping () -> Void) -> Void
        var submit: () -> WatchSend.Submitted
        var report: (WatchSend.Refusal) -> Void
        var schedule: (_ seconds: Int, _ work: @escaping () -> Void) -> Void
    }
    private(set) var state = WatchSend.State()
    private let ports: Ports
    init(ports: Ports) { self.ports = ports }

    func feed(_ event: WatchSend.Event) {
        WatchSend.run(&state, event) { effect in
            switch effect {
            case .observeForeground: ports.observeForeground()
            case .activate: return ports.activate()
            case .enqueue: ports.enqueue { [weak self] in self?.feed(.send) }
            case .submit: return .submitted(ports.submit())
            case let .report(refusal): ports.report(refusal)
            case let .schedule(seconds): ports.schedule(seconds) { [weak self] in self?.feed(.retry) }
            }
            return nil
        }
    }
}
