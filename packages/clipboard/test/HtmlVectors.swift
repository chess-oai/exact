import AppKit
import ExactPackage

// Each input of the JSON list in argv[1] written as text/html through Apple's module on a private pasteboard; the
// sanitized HTML it wrote, or its refusal, in argv[2].
@main
struct HtmlVectors {
    static func main() {
        let session = UUID().uuidString
        let context = ExactPackageContext(agent: true, session: session, hostSession: session,
                                          changed: { _ in }, log: { _ in }, now: { 0 }, file: { _ in nil })
        let module = ClipboardModule(context: context)
        let board = NSPasteboard(name: .init("exact.agent.clipboard." + session))
        defer { board.releaseGlobally() }
        let data = try! Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))
        let inputs = (try! JSONSerialization.jsonObject(with: data) as! [[String: Any]]).map { $0["input"] as! String }
        var out: [Any] = []
        for input in inputs {
            board.clearContents()
            var answer: [String: Any]?
            module.later("write", ["data": [["text/html": input]]], preferred: nil) { answer = $0 }
            let end = Date(timeIntervalSinceNow: 20)
            while answer == nil && Date() < end { _ = RunLoop.main.run(mode: .default, before: end) }
            if let error = answer?["error"] as? String {
                out.append(["error": error, "message": answer?["message"] ?? ""])
            } else if let bytes = board.data(forType: .html), var html = String(data: bytes, encoding: .utf8) {
                if html.hasPrefix("\u{feff}") { html.removeFirst() }
                out.append(html)
            } else {
                out.append(["error": "none written"])
            }
        }
        try! JSONSerialization.data(withJSONObject: out, options: [.sortedKeys]).write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
    }
}
