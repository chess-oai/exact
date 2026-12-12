import AppKit
import ExactPackage
import ImageIO
import UniformTypeIdentifiers

private final class PromisedText: NSObject, NSPasteboardItemDataProvider {
    func pasteboard(_ pasteboard: NSPasteboard?, item: NSPasteboardItem, provideDataForType type: NSPasteboard.PasteboardType) {
        preconditionFailure("the clipboard fetched a promised \(type.rawValue) representation")
    }
}

@main
struct ReadTests {
    static func main() {
        let session = UUID().uuidString
        let directory = URL(fileURLWithPath: CommandLine.arguments[0]).deletingLastPathComponent()
        let context = ExactPackageContext(agent: true, session: session, hostSession: session,
                                          changed: { _ in }, log: { _ in }, now: { 0 },
                                          file: { directory.appendingPathComponent(String($0.dropFirst("app:/".count))) })
        let module = ClipboardModule(context: context)
        let board = NSPasteboard(name: .init("exact.agent.clipboard." + session))
        defer { board.releaseGlobally() }

        func call(_ name: String, _ args: [String: Any] = [:]) -> [String: Any] {
            var answer: [String: Any]?
            module.later(name, args, preferred: nil) { answer = $0 }
            if name == "read" || name == "readText" {
                precondition(answer == nil, "clipboard \(name) must run off the main thread (#2302)")
            }
            let end = Date(timeIntervalSinceNow: 10)
            while answer == nil && Date() < end { _ = RunLoop.main.run(mode: .default, before: end) }
            return answer!
        }
        func check(_ items: [NSPasteboardItem], _ strings: [String]) {
            board.clearContents()
            if !items.isEmpty { precondition(board.writeObjects(items)) }
            let answer = call("read")["exact:answer"] as? [[String: String]]
            precondition(answer == strings.map { ["text/plain": $0] })
            precondition(call("readText")["exact:answer"] as? String == (strings.first ?? ""))
        }
        func item(_ text: String, _ type: NSPasteboard.PasteboardType) -> NSPasteboardItem {
            let item = NSPasteboardItem()
            precondition(item.setString(text, forType: type))
            return item
        }
        func writeItem(_ record: [String: Any]) -> [String: Any] {
            var answer: [String: Any]?
            module.later("write", ["data": [record]], preferred: nil) { answer = $0 }
            let end = Date(timeIntervalSinceNow: 10)
            while answer == nil && Date() < end { _ = RunLoop.main.run(mode: .default, before: end) }
            return answer!
        }
        let html = #"<b onclick="void 0">Résumé</b> <a href="javascript:void(0)">note</a><script>discard</script><a href="https://example.org/">safe</a>"#
        for fallback in [nil, "", "plain"] as [String?] {
            var record = ["text/html": html]
            record["text/plain"] = fallback
            precondition(writeItem(record).isEmpty)
            precondition(board.pasteboardItems?.count == 1)
            let item = board.pasteboardItems!.first!
            let data = item.data(forType: .html)!
            let stored = String(decoding: data, as: UTF8.self)
            precondition(stored.contains("<b>Résumé</b>") && stored.contains("<a>note</a>"))
            precondition(stored.contains("https://example.org/") && !stored.contains("script") && !stored.contains("discard"))
            precondition(item.string(forType: .string) == fallback)
        }
        let nearLimit = "<p>" + String(repeating: "a", count: 1_048_560 - 7) + "</p>"
        precondition(writeItem(["text/html": nearLimit]).isEmpty)
        precondition(board.data(forType: .html) == Data(nearLimit.utf8))
        let change = board.changeCount
        precondition(writeItem(["text/html": String(repeating: "&", count: 220_000)])["error"] as? String == "DataError")
        let nested = String(repeating: "<div>", count: 700) + "note" + String(repeating: "</div>", count: 700)
        precondition(writeItem(["text/html": nested])["error"] as? String == "NotAllowedError")
        precondition(board.changeCount == change)
        let plain = NSPasteboard.PasteboardType(UTType.plainText.identifier)
        check([], [])
        check([item("first", plain), item("second", .string)], ["first", "second"])
        check([item("", plain), item("next", .string)], ["", "next"])
        let both = item("generic", plain)
        precondition(both.setString("standard", forType: .string))
        check([both], ["standard"])
        for (type, encoding) in [(UTType.utf16PlainText, String.Encoding.utf16LittleEndian),
                                 (.utf16ExternalPlainText, .utf16BigEndian), (.utf16ExternalPlainText, .utf16)] {
            let item = NSPasteboardItem()
            precondition(item.setData("héllo".data(using: encoding)!, forType: .init(type.identifier)))
            check([item], ["héllo"])
        }
        let legacyType = "com.apple.traditional-mac-plain-text"
        let legacy = NSPasteboardItem()
        precondition(legacy.setData("café".data(using: .macOSRoman)!, forType: .init(legacyType)))
        check([legacy], ["café"])
        precondition((try? ClipboardModule.decodeText(Data([0xff, 0x80]), type: .utf8PlainText)) == nil)
        precondition((try? ClipboardModule.decodeText(Data([0xff]), type: .utf16PlainText)) == nil)
        let pixels = CGContext(data: nil, width: 8, height: 4, bitsPerComponent: 8, bytesPerRow: 32,
                               space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
        let jpeg = NSMutableData()
        let dest = CGImageDestinationCreateWithData(jpeg, UTType.jpeg.identifier as CFString, 1, nil)!
        CGImageDestinationAddImage(dest, pixels.makeImage()!, [kCGImagePropertyOrientation: 6] as CFDictionary)
        precondition(CGImageDestinationFinalize(dest))
        guard case .success(let image) = ClipboardModule.sanitizedRaster(jpeg as Data, type: .jpeg) else {
            fatalError("could not convert oriented JPEG")
        }
        precondition(image.width == 4 && image.height == 8)
        precondition(writeItem(["image/png": ["base64": image.png.base64EncodedString()], "text/html": html, "text/plain": "note"]).isEmpty)
        let mixed = board.pasteboardItems!
        precondition(mixed.count == 1 && mixed[0].string(forType: .string) == "note")
        precondition(mixed[0].data(forType: .html) != nil && mixed[0].data(forType: .png) != nil)
        precondition(NSImage(data: mixed[0].data(forType: .tiff)!) != nil)

        func binaryItem(_ bytes: Data, _ identifier: String) -> NSPasteboardItem {
            let item = NSPasteboardItem()
            precondition(item.setData(bytes, forType: .init(identifier)))
            return item
        }
        // A 16×16 Windows cursor with a 32-bit bitmap and an empty transparency mask.
        var cursor = Data([0, 0, 2, 0, 1, 0, 16, 16, 0, 0, 0, 0, 0, 0, 104, 4, 0, 0, 22, 0, 0, 0])
        cursor.append(contentsOf: [40, 0, 0, 0, 16, 0, 0, 0, 32, 0, 0, 0, 1, 0, 32, 0])
        cursor.append(Data(count: 24))
        cursor.append(Data(repeating: 255, count: 16 * 16 * 4))
        cursor.append(Data(count: 16 * 4))
        let externalUTF16 = Data([0, 0xe9])
        let uppercaseUTF16 = "PUBLIC.UTF16-EXTERNAL-PLAIN-TEXT"
        let fixtures: [(String, [NSPasteboardItem], Set<String>)] = [
            ("empty", [], []),
            ("plain text", [item("text", plain)], ["text/plain"]),
            ("PNG", [binaryItem(image.png, UTType.png.identifier)], ["image/png"]),
            ("PNG with uppercase identifier", [binaryItem(image.png, "PUBLIC.PNG")], ["image/png"]),
            ("JPEG", [binaryItem(jpeg as Data, UTType.jpeg.identifier)], ["image/png"]),
            ("JPEG with uppercase identifier", [binaryItem(jpeg as Data, "PUBLIC.JPEG")], ["image/png"]),
            ("Windows cursor", [binaryItem(cursor, "com.microsoft.cur")], []),
            ("UTF-16 text with uppercase identifier", [binaryItem(externalUTF16, uppercaseUTF16)], ["text/plain"]),
            ("text and image in separate items", [item("text", .string), binaryItem(image.png, UTType.png.identifier)], ["text/plain", "image/png"]),
            ("URL alone", [item("https://example.org/", .URL)], []),
            ("HTML alone", [item(html, .html)], []),
        ]
        func changeToken() -> String {
            let reply = call("changeCount")
            guard let token = reply["exact:answer"] as? String else { fatalError("changeCount: \(reply)") }
            return token
        }
        let promised = NSPasteboardItem()
        precondition(promised.setDataProvider(PromisedText(), forTypes: [.string]))
        board.clearContents()
        precondition(board.writeObjects([promised]))
        precondition(call("has", ["type": "text/plain"])["exact:answer"] as? Bool == true)
        var failures: [String] = []
        for (name, items, expected) in fixtures {
            let before = changeToken()
            board.clearContents()
            if !items.isEmpty { precondition(board.writeObjects(items)) }
            let after = changeToken()
            precondition(after != before, name)
            let reply = call("read")
            guard let records = reply["exact:answer"] as? [[String: String]] else {
                failures.append("\(name): \(reply)")
                continue
            }
            let readTypes = Set(records.flatMap(\.keys))
            precondition(readTypes == expected, "\(name): \(readTypes)")
            for type in ["text/plain", "image/png", "image/jpeg", "text/uri-list", "text/html"] {
                let reply = call("has", ["type": type])
                if reply["exact:answer"] as? Bool != readTypes.contains(type) {
                    failures.append("\(name), \(type): \(reply)")
                }
            }
            precondition(changeToken() == after, name)
        }
        precondition(failures.isEmpty, failures.joined(separator: "\n"))
        check([binaryItem(externalUTF16, uppercaseUTF16)], ["é"])
        let full = String(repeating: "é", count: 524288)
        check([item(full, .string)], [full])
        board.clearContents()
        precondition(board.writeObjects([item(full, .string), item("x", plain)]))
        precondition(call("read")["error"] as? String == "DataError")
        precondition(call("readText")["exact:answer"] as? String == full)

        // changeCount() returns an opaque session token, never the raw system counter or delta (#3239).
        let token1 = changeToken()
        precondition(token1 != String(board.changeCount), "changeCount leaked raw counter: \(token1)")
        precondition(changeToken() == token1)
        for i in 0..<3 {
            board.clearContents()
            precondition(board.writeObjects([item("bump-\(i)", .string)]))
        }
        let token2 = changeToken()
        precondition(token2 != token1 && token2 != String(board.changeCount))
        precondition(Int(token1) == nil && Int(token2) == nil, "changeCount token must be opaque")

        // read({ types }) fetches only requested representations (#3239):
        // 1. Mixed item with promised text + real PNG: image-only read never invokes PromisedText.
        let imageWithPromisedText = NSPasteboardItem()
        precondition(imageWithPromisedText.setData(image.png, forType: .png))
        precondition(imageWithPromisedText.setDataProvider(PromisedText(), forTypes: [.string]))
        board.clearContents()
        precondition(board.writeObjects([imageWithPromisedText]))
        let imgOnlyReply = call("read", ["types": ["image/png", "image/png", "text/html"]])
        let imgOnly = imgOnlyReply["exact:answer"] as? [[String: String]]
        precondition(imgOnly?.count == 1 && Set(imgOnly![0].keys) == ["image/png"], "image-only read: \(imgOnlyReply)")
        precondition((call("read", ["types": [] as [String]])["exact:answer"] as? [[String: String]])?.isEmpty == true)
        precondition((call("read", ["types": ["text/html"]])["exact:answer"] as? [[String: String]])?.isEmpty == true)

        // 2. Mixed item with promised PNG + real text: text-only read never invokes PromisedText (image provider).
        let textWithPromisedImage = NSPasteboardItem()
        precondition(textWithPromisedImage.setString("caption", forType: .string))
        precondition(textWithPromisedImage.setDataProvider(PromisedText(), forTypes: [.png]))
        board.clearContents()
        precondition(board.writeObjects([textWithPromisedImage]))
        let textOnlyReply = call("read", ["types": ["text/plain"]])
        precondition(textOnlyReply["exact:answer"] as? [[String: String]] == [["text/plain": "caption"]], "text-only read: \(textOnlyReply)")

        // 3. Oversized >1 MiB text beside a valid PNG succeeds for image-only read, still fails DataError for read().
        let oversizedTextWithPng = NSPasteboardItem()
        precondition(oversizedTextWithPng.setString(String(repeating: "a", count: 1_048_577), forType: .string))
        precondition(oversizedTextWithPng.setData(image.png, forType: .png))
        board.clearContents()
        precondition(board.writeObjects([oversizedTextWithPng]))
        precondition((call("read", ["types": ["image/png"]])["exact:answer"] as? [[String: String]])?.count == 1)
        precondition(call("read")["error"] as? String == "DataError")

        // 4. Corrupt PNG beside valid text succeeds for text-only read, still fails DataError for read().
        let corruptPngWithText = NSPasteboardItem()
        precondition(corruptPngWithText.setString("kept", forType: .string))
        precondition(corruptPngWithText.setData(Data("not a png".utf8), forType: .png))
        board.clearContents()
        precondition(board.writeObjects([corruptPngWithText]))
        precondition(call("read", ["types": ["text/plain"]])["exact:answer"] as? [[String: String]] == [["text/plain": "kept"]])
        precondition(call("read")["error"] as? String == "DataError")

        // 5. Text-only clipboard answers [] to image-only read; invalid types reject TypeError (including JSON-bridged values).
        board.clearContents()
        precondition(board.writeObjects([item("plain", .string)]))
        precondition((call("read", ["types": ["image/png"]])["exact:answer"] as? [[String: String]])?.isEmpty == true)
        for json in [
            #"{"types":null}"#,
            #"{"types":"image/png"}"#,
            #"{"types":[123]}"#,
            #"{"types":[true]}"#,
            #"{"types":["text/plain",null]}"#,
        ] {
            let decoded = try! JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]
            precondition(call("read", decoded)["error"] as? String == "TypeError", "expected TypeError for \(json)")
        }
    }
}
