// Exercises `AttestationModule.profileEnvironment` and `ExactProvisioningProfile`
// over fixture provisioning profiles (bounded 1 MiB scan, `</plist>` searched after
// `<?xml`, absent profile returning `"production"` on iOS/tvOS devices and `nil` on macOS).
import ExactPackage
import Foundation

@main struct AttestationEnvironmentCheck {
    static func main() {
        var failures = 0
        func expect(_ ok: Bool, _ name: String, _ detail: @autoclosure () -> String) {
            if !ok { failures += 1 }
            print("\(ok ? "PASS" : "FAIL") \(name)\(ok ? "" : ": \(detail())")")
        }

        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("exact-attest-env-\(UUID().uuidString)", isDirectory: true)
        try! FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let head = Data([0x30, 0x82, 0x01, 0x00, 0x00, 0xff])
        let tail = Data([0x00, 0xfe, 0x30, 0x05])
        func plist(_ body: String) -> Data {
            head + Data("<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict>\(body)</dict></plist>".utf8) + tail
        }
        func write(_ name: String, _ data: Data) -> URL {
            let url = dir.appendingPathComponent(name)
            try! data.write(to: url)
            return url
        }
        func check(_ name: String, _ url: URL, missingIsProduction: Bool = true, want: String?) {
            let got = AttestationModule.profileEnvironment(at: url, missingIsProduction: missingIsProduction)
            expect(got == want, name, "got \(String(describing: got)), want \(String(describing: want))")
        }

        let dev = write("dev.mobileprovision", plist(
            "<key>Entitlements</key><dict><key>com.apple.developer.devicecheck.appattest-environment</key><array><string>development</string><string>production</string></array><key>get-task-allow</key><true/></dict>"))
        check("development profile with array entitlement and get-task-allow true", dev, want: "development")

        let adhoc = write("adhoc.mobileprovision", plist(
            "<key>Entitlements</key><dict><key>com.apple.developer.devicecheck.appattest-environment</key><array><string>development</string><string>production</string></array><key>get-task-allow</key><false/></dict>"))
        check("distribution profile with get-task-allow false", adhoc, want: "production")

        let explicit = write("explicit-prod.mobileprovision", plist(
            "<key>Entitlements</key><dict><key>com.apple.developer.devicecheck.appattest-environment</key><string>production</string><key>get-task-allow</key><true/></dict>"))
        check("explicit single-string appattest-environment wins over get-task-allow", explicit, want: "production")

        let reversedOnly = write("reversed.mobileprovision", head + Data("</plist><?xml version=\"1.0\"?><plist><dict/>".utf8))
        check("closing plist tag only before xml header is refused", reversedOnly, want: nil)

        let reversedThenValid = write("reversed-valid.mobileprovision",
            head + Data("</plist>".utf8) + plist("<key>Entitlements</key><dict><key>get-task-allow</key><true/></dict>"))
        check("closing plist tag before xml header with valid plist after", reversedThenValid, want: "development")

        let validDev = plist("<key>Entitlements</key><dict><key>get-task-allow</key><true/></dict>")
        let exactLimit = validDev + Data(repeating: 0x00, count: ExactProvisioningProfile.maxBytes - validDev.count)
        check("exactly 1 MiB", write("exact-1mib.mobileprovision", exactLimit), want: "development")
        check("over 1 MiB is refused", write("over-1mib.mobileprovision", exactLimit + Data([0x00])), want: nil)
        check("empty file", write("empty.mobileprovision", Data()), want: nil)

        let dirAsFile = dir.appendingPathComponent("dir.mobileprovision", isDirectory: true)
        try! FileManager.default.createDirectory(at: dirAsFile, withIntermediateDirectories: true)
        check("directory instead of profile", dirAsFile, want: nil)

        let brokenLink = dir.appendingPathComponent("broken-link.mobileprovision")
        try! FileManager.default.createSymbolicLink(atPath: brokenLink.path, withDestinationPath: dir.appendingPathComponent("absent").path)
        check("broken symlink is unreadable, not missing", brokenLink, want: nil)

        let missing = dir.appendingPathComponent("missing.mobileprovision")
        check("missing profile on iOS/tvOS device (App Store / TestFlight)", missing, missingIsProduction: true, want: "production")
        check("missing profile on macOS ad-hoc build", missing, missingIsProduction: false, want: nil)
        expect(AttestationModule.environment() == nil, "unsigned macOS process has no attestation environment", String(describing: AttestationModule.environment()))

        if failures > 0 { exit(1) }
    }
}
