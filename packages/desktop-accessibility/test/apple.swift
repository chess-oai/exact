import AppKit
import ApplicationServices
import ExactPackage

@main
struct DesktopAccessibilityTests {
    static func main() {
        _ = NSApplication.shared

        // Coordinate validation: finite Float/Double accepted, booleans/strings/overflow rejected.
        precondition(DesktopAccessibility.coordinate(12.5) == 12.5)
        precondition(DesktopAccessibility.coordinate(-40) == -40)
        precondition(DesktopAccessibility.coordinate(true) == nil)
        precondition(DesktopAccessibility.coordinate(false) == nil)
        precondition(DesktopAccessibility.coordinate("12") == nil)
        precondition(DesktopAccessibility.coordinate(Double.nan) == nil)
        precondition(DesktopAccessibility.coordinate(Double.infinity) == nil)
        precondition(DesktopAccessibility.coordinate(1e39) == nil)
        precondition(DesktopAccessibility.coordinate(nil) == nil)

        // Role mapping: subrole takes precedence over role, unmapped falls back to generic.
        precondition(DesktopAccessibility.mapRole(role: kAXTextFieldRole, subrole: kAXSecureTextFieldSubrole) == "textbox")
        precondition(DesktopAccessibility.mapRole(role: kAXTextFieldRole, subrole: kAXSearchFieldSubrole) == "searchbox")
        precondition(DesktopAccessibility.mapRole(role: kAXCheckBoxRole, subrole: kAXSwitchSubrole) == "switch")
        precondition(DesktopAccessibility.mapRole(role: kAXGroupRole, subrole: "AXApplicationAlertDialog") == "alertdialog")
        precondition(DesktopAccessibility.mapRole(role: kAXButtonRole, subrole: "") == "button")
        precondition(DesktopAccessibility.mapRole(role: kAXPopUpButtonRole, subrole: "") == "combobox")
        precondition(DesktopAccessibility.mapRole(role: "AXUnknownCustomRole", subrole: "") == "generic")

        // Name resolution precedence and secure-field protection.
        precondition(DesktopAccessibility.resolvedName(
            subrole: kAXSecureTextFieldSubrole,
            title: "Password",
            description: "Secret",
            titleElementTitle: "Pass",
            titleElementDescription: "Label",
            titleElementRole: kAXStaticTextRole,
            titleElementValue: "Enter password"
        ) == "", "secure text fields must always return an empty name")

        precondition(DesktopAccessibility.resolvedName(
            subrole: "",
            title: "  Share  ",
            description: "Desc",
            titleElementTitle: "Label",
            titleElementDescription: nil,
            titleElementRole: nil,
            titleElementValue: nil
        ) == "Share", "title takes precedence over description and titleUIElement")

        precondition(DesktopAccessibility.resolvedName(
            subrole: "",
            title: "  \n ",
            description: "  Export PDF ",
            titleElementTitle: "Label",
            titleElementDescription: nil,
            titleElementRole: nil,
            titleElementValue: nil
        ) == "Export PDF", "whitespace-only title falls back to description")

        precondition(DesktopAccessibility.resolvedName(
            subrole: "",
            title: nil,
            description: nil,
            titleElementTitle: "  File Name ",
            titleElementDescription: "Desc",
            titleElementRole: kAXStaticTextRole,
            titleElementValue: "Value"
        ) == "File Name", "explicit AXTitleUIElement title is used when control has no title or description")

        precondition(DesktopAccessibility.resolvedName(
            subrole: "",
            title: nil,
            description: nil,
            titleElementTitle: nil,
            titleElementDescription: nil,
            titleElementRole: kAXStaticTextRole,
            titleElementValue: "  Recipient  "
        ) == "Recipient", "static text AXValue is read only via explicit AXTitleUIElement")

        precondition(DesktopAccessibility.resolvedName(
            subrole: "",
            title: nil,
            description: nil,
            titleElementTitle: nil,
            titleElementDescription: nil,
            titleElementRole: kAXTextFieldRole,
            titleElementValue: "typed secret"
        ) == "", "non-static-text AXTitleUIElement AXValue must never be read")

        // Trust state transitions and later() dispatch.
        precondition(DesktopAccessibility.trustState(trusted: false, asked: false) == "prompt")
        precondition(DesktopAccessibility.trustState(trusted: false, asked: true) == "denied")
        precondition(DesktopAccessibility.trustState(trusted: true, asked: false) == "granted")
        precondition(DesktopAccessibility.trustState(trusted: true, asked: true) == "granted")

        var trusted = false
        var active = false
        var asked = false
        var prompted = 0
        var changed: [String] = []
        var hitOnMainThread: Bool?
        var revokeDuringHit = false

        let context = ExactPackageContext(
            agent: false,
            session: "ax-test",
            changed: { changed.append($0) },
            log: { _ in },
            now: { 0 }
        )
        let module = DesktopAccessibility(
            context: context,
            trusted: { prompt in
                if prompt { prompted += 1 }
                return trusted
            },
            isActive: { active },
            asked: { asked },
            setAsked: { asked = $0 },
            hitAt: { x, y, checkTrusted, checkAsked in
                hitOnMainThread = Thread.isMainThread
                guard checkTrusted() else {
                    return DesktopAccessibility.deniedError(asked: checkAsked())
                }
                if revokeDuringHit {
                    trusted = false
                }
                return [
                    "role": "button",
                    "name": "Share",
                    "frame": ["x": Double(x), "y": Double(y), "width": 40.0, "height": 20.0],
                    "app": ["name": "Preview", "bundleId": "com.apple.Preview", "pid": 42],
                ]
            }
        )

        func call(_ name: String, _ args: [String: Any] = [:]) -> [String: Any] {
            var answer: [String: Any]?
            module.later(name, args, preferred: nil) { answer = $0 }
            let deadline = Date().addingTimeInterval(5)
            while answer == nil && Date() < deadline {
                _ = RunLoop.main.run(mode: .default, before: deadline)
            }
            precondition(answer != nil, "\(name) did not reply")
            return answer!
        }

        // Initial untrusted & unasked -> prompt; elementAtPoint tells caller to requestAccessibility first.
        let initial = call("accessibilityStatus")
        precondition(initial["available"] as? Bool == true && initial["state"] as? String == "prompt")
        let beforePrompt = call("elementAtPoint", ["x": 10.0, "y": 20.0])
        precondition(beforePrompt["error"] as? String == "NotAllowedError")
        precondition(beforePrompt["message"] as? String == "requestAccessibility first")

        // requestAccessibility while inactive -> NotAllowedError without prompting or marking asked.
        let inactiveReq = call("requestAccessibility")
        precondition(inactiveReq["error"] as? String == "NotAllowedError")
        precondition(!asked && prompted == 0)

        // requestAccessibility while active -> prompts, marks asked, notifies status, returns denied.
        active = true
        let activeReq = call("requestAccessibility")
        precondition(asked && prompted == 1)
        precondition(activeReq["available"] as? Bool == true && activeReq["state"] as? String == "denied")
        precondition(changed.contains("desktop-accessibility.accessibilityStatus"))

        // Untrusted after asking -> NotAllowedError without "requestAccessibility first".
        let afterPrompt = call("elementAtPoint", ["x": 10.0, "y": 20.0])
        precondition(afterPrompt["error"] as? String == "NotAllowedError" && afterPrompt["message"] == nil)

        // Invalid coordinates -> TypeError.
        precondition(call("elementAtPoint", ["x": "bad", "y": 0.0])["error"] as? String == "TypeError")
        precondition(call("elementAtPoint", ["x": true, "y": 0.0])["error"] as? String == "TypeError")
        precondition(call("elementAtPoint", ["x": 1e39, "y": 0.0])["error"] as? String == "TypeError")
        precondition(call("unknownOp")["error"] as? String == "NotSupportedError")

        // Trusted lookup runs off the main thread and returns element on main thread.
        trusted = true
        precondition(call("accessibilityStatus")["state"] as? String == "granted")
        let hit = call("elementAtPoint", ["x": 12.0, "y": 34.0])
        precondition(hitOnMainThread == false, "AX lookup must run off the main thread")
        precondition(hit["role"] as? String == "button" && hit["name"] as? String == "Share")
        let app = hit["app"] as? [String: Any]
        precondition(app?["name"] as? String == "Preview" && app?["bundleId"] as? String == "com.apple.Preview")

        // Trust revoked mid-lookup -> refused on main thread before replying.
        revokeDuringHit = true
        let revoked = call("elementAtPoint", ["x": 12.0, "y": 34.0])
        precondition(revoked["error"] as? String == "NotAllowedError")

        // After destroy, elementAtPoint aborts cleanly.
        trusted = true
        revokeDuringHit = false
        var destroyed = false
        module.destroy { destroyed = true }
        precondition(destroyed)
        precondition(call("elementAtPoint", ["x": 12.0, "y": 34.0])["error"] as? String == "AbortError")

        // Real system initializer sanity check (never crashes, whether or not TCC trust is granted).
        let live = DesktopAccessibility(context: context)
        var liveStatus: [String: Any]?
        live.later("accessibilityStatus", [:], preferred: nil) { liveStatus = $0 }
        precondition(liveStatus?["available"] as? Bool == true)
        let state = liveStatus?["state"] as? String ?? ""
        precondition(["granted", "prompt", "denied"].contains(state), "unexpected live state: \(state)")
        var liveHit: [String: Any]?
        live.later("elementAtPoint", ["x": 1.0, "y": 1.0], preferred: nil) { liveHit = $0 }
        let liveDeadline = Date().addingTimeInterval(5)
        while liveHit == nil && Date() < liveDeadline {
            _ = RunLoop.main.run(mode: .default, before: liveDeadline)
        }
        precondition(liveHit != nil, "live elementAtPoint must settle")
        live.destroy {}
    }
}
