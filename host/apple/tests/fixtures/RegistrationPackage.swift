import ExactPackage
import Foundation

final class RegistrationPackage: ExactPackage {
    let context: ExactPackageContext
    private var preflight: (([String: Any]) -> Void)?
    private var probeStatus: [String: Any] = ["state": "granted"]
    private var installed: Set<UInt64> = []

    init(context: ExactPackageContext) { self.context = context }

    func later(_ name: String, _ args: [String: Any], preferred: Any?, reply: @escaping ([String: Any]) -> Void) {
        switch name {
        case "status":
            precondition(preflight == nil)
            preflight = reply
        case "sync-status":
            reply(["state": "granted"])
        case "set-status":
            probeStatus = args
            reply([:])
        case "probe-status":
            reply(probeStatus)
        case "discarded-status":
            break
        case "finish":
            finishPreflight(onWorker: args["worker"] as? Bool == true)
            reply([:])
        case "ordinary":
            reply(callContext().merging(["main": Thread.isMainThread]) { _, new in new })
        case "watch":
            context.emit("watched", [])
            reply(["watching": true])
        case "send-work":
            context.emit("started", [context.request ?? 0])
            reply(["started": true])
        case "interleave":
            finishPreflight(onWorker: args["worker"] as? Bool == true)
            reply(callContext())
        case "reenter":
            context.emit("reenter", [])
            reply(callContext())
        case "asset":
            let path = args["path"] as? String ?? ""
            if args["worker"] as? Bool == true {
                DispatchQueue.global(qos: .userInitiated).async { [context] in
                    reply(["path": context.asset(path)?.path ?? NSNull()])
                }
            } else {
                reply(["path": context.asset(path)?.path ?? NSNull()])
            }
        default:
            guard let number = context.registration else { return reply(["error": "missing number"]) }
            installed.insert(number)
            context.emit("installed", [], registration: number)
            reply(["installed": true])
        }
    }

    func release(_ name: String) {
        context.emit("unwatched", [name])
    }

    func release(_ name: String, args: [String: Any]) {
        guard let number = context.registration else {
            context.emit("unwatched-group", [name])
            return
        }
        let removed = installed.remove(number) != nil
        context.emit("released", [removed], registration: number)
    }

    func cancel(_ request: Int) {
        context.emit("cancelled", [request], registration: context.registration)
    }

    private func callContext() -> [String: Any] {
        ["registration": context.registration as Any? ?? NSNull(),
         "origin": context.origin, "request": context.request as Any? ?? NSNull()]
    }

    private func finishPreflight(onWorker: Bool) {
        guard let complete = preflight else { preconditionFailure("no pending status probe") }
        preflight = nil
        guard onWorker else { return complete(["state": "granted"]) }
        let returned = DispatchSemaphore(value: 0)
        DispatchQueue.global().async {
            complete(["state": "granted"])
            returned.signal()
        }
        precondition(returned.wait(timeout: .now() + 10) == .success)
    }
}
