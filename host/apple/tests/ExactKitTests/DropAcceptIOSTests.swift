// @ref LLP 1094.002 D1–D6 — UIKit's side of drop acceptance and custom drag data: how
// `DropItems` reads an item with and without a written `dropAccept`; delayed loads that all
// start in `performDrop:` and in a field's `.delegate` `willPerformDrop:`; the 1 MiB budget
// whatever order loads finish in, rejected items ahead of it, and the 256-item window for
// custom data; nested drop targets, a binding that flips under a drag held still, and the
// leaves of an asynchronous drop; the provenance of the app's own drag; a field's text drop
// proposals on `UITextField` and `UITextView`; `WindowDrops` across a route swap; UIKit's
// spring loading on a `NodeView`, bar buttons and a `UITab`, and segmented controls that stay
// authored; and VoiceOver drop points that put the node's ahead of UIKit's on native controls.
#if os(iOS)
import UIKit
import UniformTypeIdentifiers
import XCTest
@testable import ExactControls
@testable import ExactDragIn
@testable import ExactDragOut
@testable import ExactGroupedLists
@testable import ExactKit
@testable import ExactNavigation

final class DropAcceptIOSTests: XCTestCase {
    private var windows: [UIWindow] = []
    private var sessions: [ExactSession] = []
    private var folder: URL!

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("ios-drop-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDown() {
        for session in sessions { session.destroy() }
        sessions = []
        for win in windows { win.isHidden = true }
        windows = []
        try? FileManager.default.removeItem(at: folder)
        super.tearDown()
    }

    private func fixture(_ name: String, _ bytes: String = "data") throws -> URL {
        let url = folder.appendingPathComponent(name)
        try Data(bytes.utf8).write(to: url)
        return url
    }

    private func makePresenter(_ ops: [[String: Any]], in shared: UIWindow? = nil, frame: CGRect? = nil) -> (Presenter, UIWindow) {
        let p = Presenter()
        let win: UIWindow
        if let shared {
            win = shared
        } else {
            win = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
            win.makeKeyAndVisible()
            windows.append(win)
        }
        p.viewport.frame = frame ?? win.bounds
        win.addSubview(p.viewport)
        // Stands in for the session: each drop is heard as kind 38, and the runner takes it
        p.onDrop = { [unowned p] id, line in p.onClipboard?(id, 38, line); return true }
        p.apply(wireBatch(ops))
        return (p, win)
    }

    private func target(_ p: Presenter) throws -> DropTarget { try XCTUnwrap(p.dragIn as? DropTarget) }
    private func drops(_ p: Presenter) throws -> WindowDrops { try XCTUnwrap(try target(p).drops) }
    private let quiet = QuietDropDelegate()
    private lazy var interaction = UIDropInteraction(delegate: quiet)

    private func center(_ view: UIView) -> CGPoint {
        view.convert(CGPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
    }

    /// A provider of `data` as `type`; with a `gate`, its load completes once the gate opens and then opens `next`
    private func customProvider(_ type: String, _ data: String, gate: DispatchSemaphore? = nil) -> NSItemProvider {
        let p = NSItemProvider()
        if let apple = DragAccept.appleCustomType(type) {
            p.registerDataRepresentation(forTypeIdentifier: apple, visibility: .all) { done in
                let finish = { done(Data(data.utf8), nil) }
                if let gate {
                    DispatchQueue.global().async { gate.wait(); finish() }
                } else {
                    finish()
                }
                return nil
            }
        }
        return p
    }

    private func fileProvider(_ url: URL?, type: UTType, inPlace: Bool = false, gate: DispatchSemaphore? = nil) -> NSItemProvider {
        let p = NSItemProvider()
        p.registerFileRepresentation(forTypeIdentifier: type.identifier, fileOptions: inPlace ? [.openInPlace] : [], visibility: .all) { done in
            let answer = { done(url, inPlace, url == nil ? CocoaError(.fileNoSuchFile) : nil) }
            if let gate { DispatchQueue.global().async { gate.wait(); answer() } } else { answer() }
            return nil
        }
        return p
    }

    private func markExact(_ provider: NSItemProvider) {
        provider.registerDataRepresentation(forTypeIdentifier: NodeItem.type, visibility: .all) { done in done(Data(), nil); return nil }
    }

    // MARK: 1. Lifting custom data alone, its VoiceOver name, and item counts

    func testOutboundCustomOnlyLiftVoiceOverLabelAndItemCounts() throws {
        if ExactEnv.agentPaints { throw XCTSkip("none while agent paints") }
        let (p, _) = makePresenter([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 10, "kind": "view", "props": ["draggable": "true", "dataTransferType": "x-exact/landmark", "dataTransferData": ""]],
            ["op": "create", "id": 11, "kind": "view", "props": ["draggable": "true", "dataTransferType": "x-exact/landmark", "dataTransferData": "secret-id-1016"]],
            ["op": "create", "id": 12, "kind": "view", "props": [
                "draggable": "true", "dataTransferType": "x-exact/landmark", "dataTransferData": "1016",
                "dataTransferText": "Fuji", "dataTransferUrl": "https://example.com/1016",
                "dataTransferFiles": "assets/a.jpg",
            ]],
            ["op": "create", "id": 13, "kind": "view", "props": [
                "draggable": "true", "dataTransferType": "x-exact/album", "dataTransferData": "c1",
                "dataTransferFiles": "assets/a.jpg\nassets/b.jpg",
            ]],
            ["op": "create", "id": 14, "kind": "view", "props": [
                "draggable": "true", "dataTransferType": "x-exact/landmark", "dataTransferData": "7",
                "dataTransferText": "", "dataTransferHtml": "<b>Fuji</b>",
            ]],
            ["op": "children", "id": 1, "ids": [10, 11, 12, 13, 14]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 50.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 12, "x": 0.0, "y": 100.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 13, "x": 0.0, "y": 150.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 14, "x": 0.0, "y": 200.0, "w": 100.0, "h": 40.0],
        ])

        // Formatted text with custom data and empty text: one item, its formats, then its custom data last
        let formattedTypes = try XCTUnwrap(DragItems.items(of: try XCTUnwrap(p.views[14]), in: nil).first).itemProvider.registeredTypeIdentifiers
        XCTAssertTrue(formattedTypes.contains(UTType.html.identifier), "\(formattedTypes)")
        XCTAssertEqual(formattedTypes.last, "dev.exact.type.landmark")

        let emptyCustom = try XCTUnwrap(p.views[10])
        XCTAssertTrue(DragSources.lifts(emptyCustom), "empty custom data (data=\"\") lifts")
        let emptyBuilt = DragItems.items(of: emptyCustom, in: nil)
        XCTAssertEqual(emptyBuilt.count, 1)
        XCTAssertEqual(emptyBuilt[0].itemProvider.registeredTypeIdentifiers, ["dev.exact.type.landmark"])

        // VoiceOver names the item by its `dataTransferType`, never by its `dataTransferData`
        let unlabeled = try XCTUnwrap(p.views[11])
        XCTAssertEqual(DragItems.name(of: unlabeled), "x-exact/landmark")
        XCTAssertFalse(DragItems.name(of: unlabeled)?.contains("secret") == true)

        // A card with a photo, text, a link and custom data lifts one item, its `dev.exact.type.*` registered last
        let cardBuilt = DragItems.items(of: try XCTUnwrap(p.views[12]), in: nil)
        XCTAssertEqual(cardBuilt.count, 1)
        XCTAssertEqual(cardBuilt[0].itemProvider.registeredTypeIdentifiers.last, "dev.exact.type.landmark")

        // A node of several files lifts an item per file, the custom type on the first only
        let multiBuilt = DragItems.items(of: try XCTUnwrap(p.views[13]), in: nil)
        XCTAssertEqual(multiBuilt.count, 2)
        XCTAssertTrue(multiBuilt[0].itemProvider.registeredTypeIdentifiers.contains("dev.exact.type.album"))
        XCTAssertFalse(multiBuilt[1].itemProvider.registeredTypeIdentifiers.contains("dev.exact.type.album"))
    }

    // MARK: 2. `DropItems` with and without a written `dropAccept`, a parent's `e.types`, and `willAdd`

    func testDropItemsExplicitAndOmittedMatrix() throws {
        let jpg = try fixture("a.jpg", "jpeg")
        let heic = try fixture("a.heic", "heic")
        let txt = try fixture("a.txt", "hello")
        let csv = try fixture("a.csv", "a,b")
        let html = try fixture("a.html", "<p>hi</p>")
        let rtf = try fixture("a.rtf", "{\\rtf1 hi}")

        // (a) A provider whose `dev.exact.type.landmark` is a file representation (`fileOptions: []`)
        let customFileBacked = NSItemProvider()
        customFileBacked.registerFileRepresentation(forTypeIdentifier: "dev.exact.type.landmark", fileOptions: [], visibility: .all) { done in done(txt, false, nil); return nil }
        XCTAssertEqual(DropItems.customTypes(of: customFileBacked), ["x-exact/landmark"])
        XCTAssertEqual(DropItems.kind(of: customFileBacked), .none, "a reserved dev.exact.type.* never mints a doc:")
        XCTAssertTrue(DropItems.explicitInfo(of: customFileBacked).fileCandidates.isEmpty)

        // (b) A provider whose only type, reserved, opens in place: neither `files` nor `x-exact/landmark` matches, and no `doc:`
        let reservedOpen = NSItemProvider()
        reservedOpen.registerFileRepresentation(forTypeIdentifier: "dev.exact.type.landmark", fileOptions: [.openInPlace], visibility: .all) { done in done(txt, true, nil); return nil }
        XCTAssertEqual(DropItems.kind(of: reservedOpen), .none)
        let reservedInfo = DropItems.explicitInfo(of: reservedOpen)
        XCTAssertTrue(reservedInfo.fileCandidates.isEmpty)
        XCTAssertTrue(reservedInfo.customTypes.isEmpty, "a reserved type that opens in place is no custom type either")

        // (c) A reserved type and `public.jpeg`, both opening in place: `public.jpeg` stays
        let mixedReserved = NSItemProvider()
        mixedReserved.registerFileRepresentation(forTypeIdentifier: "dev.exact.type.landmark", fileOptions: [.openInPlace], visibility: .all) { done in done(txt, true, nil); return nil }
        mixedReserved.registerFileRepresentation(forTypeIdentifier: UTType.jpeg.identifier, fileOptions: [.openInPlace], visibility: .all) { done in done(jpg, true, nil); return nil }
        XCTAssertEqual(DropItems.kind(of: mixedReserved), .file(UTType.jpeg.identifier))
        XCTAssertEqual(DropItems.explicitInfo(of: mixedReserved).fileCandidates, [UTType.jpeg.identifier])

        // (d) `public.heic` and `public.jpeg`, the HEIC opening in place or not, onto `dropAccept="image/jpeg"`
        let jpegRule = DragAccept.parseDropAcceptBound("image/jpeg").rule
        for heicInPlace in [false, true] {
            let multi = NSItemProvider()
            multi.registerFileRepresentation(forTypeIdentifier: UTType.heic.identifier, fileOptions: heicInPlace ? [.openInPlace] : [], visibility: .all) { done in done(heic, heicInPlace, nil); return nil }
            multi.registerFileRepresentation(forTypeIdentifier: UTType.jpeg.identifier, fileOptions: [], visibility: .all) { done in done(jpg, false, nil); return nil }
            let info = DropItems.explicitInfo(of: multi)
            XCTAssertEqual(info.fileCandidates, [UTType.heic.identifier, UTType.jpeg.identifier], "inPlace=\(heicInPlace)")
            XCTAssertEqual(DropItems.chosenFileIdentifier(from: info, rule: jpegRule), UTType.jpeg.identifier)
            let readExp = expectation(description: "multi-rep load \(heicInPlace)")
            DropItems.read([multi], rule: jpegRule, log: { _ in }) { files, _, _, _, _ in
                XCTAssertEqual(files.map(\.lastPathComponent), ["a.jpg"])
                readExp.fulfill()
            }
            wait(for: [readExp], timeout: 5)
        }

        // (e) A declared and a dynamic type onto a target that matches only the dynamic type's MIME type
        let dynUT = try XCTUnwrap(UTType(mimeType: "application/x-exact-dyn"))
        XCTAssertTrue(dynUT.isDynamic)
        let dynRule = DragAccept.parseDropAcceptBound("application/x-exact-dyn").rule
        let declPlusDyn = NSItemProvider()
        declPlusDyn.registerFileRepresentation(forTypeIdentifier: UTType.heic.identifier, fileOptions: [], visibility: .all) { done in done(heic, false, nil); return nil }
        declPlusDyn.registerFileRepresentation(forTypeIdentifier: dynUT.identifier, fileOptions: [], visibility: .all) { done in done(txt, false, nil); return nil }
        let dynInfo = DropItems.explicitInfo(of: declPlusDyn)
        XCTAssertEqual(dynInfo.fileCandidates, [UTType.heic.identifier, dynUT.identifier])
        XCTAssertEqual(DropItems.chosenFileIdentifier(from: dynInfo, rule: dynRule), dynUT.identifier)

        // (f) An Exact node's `.txt` and `.csv` file items in this app, with and without a written `dropAccept`
        let exactTxt = fileProvider(txt, type: .plainText)
        markExact(exactTxt)
        let exactCsv = fileProvider(csv, type: .commaSeparatedText)
        markExact(exactCsv)
        XCTAssertEqual(DropItems.kind(of: exactTxt), .words(url: false, text: true), "omitted: an Exact node's .txt reads as words")
        let csvOmittedExpected: DropItems.Kind = UTType.commaSeparatedText.conforms(to: .plainText)
            ? .words(url: false, text: true)
            : .file(UTType.commaSeparatedText.identifier)
        XCTAssertEqual(DropItems.kind(of: exactCsv), csvOmittedExpected, "omitted: an Exact node's .csv follows whether the system's CSV type conforms to plain text")
        let exactTxtInfo = DropItems.explicitInfo(of: exactTxt)
        let exactCsvInfo = DropItems.explicitInfo(of: exactCsv)
        XCTAssertEqual(exactTxtInfo.fileCandidates, [UTType.plainText.identifier])
        XCTAssertFalse(exactTxtInfo.hasText)
        XCTAssertEqual(exactCsvInfo.fileCandidates, [UTType.commaSeparatedText.identifier])
        let textStar = DragAccept.parseDropAcceptBound("text/*").rule
        let textCsv = DragAccept.parseDropAcceptBound("text/csv").rule
        XCTAssertEqual(DropItems.chosenFileIdentifier(from: exactTxtInfo, rule: textStar), UTType.plainText.identifier)
        XCTAssertEqual(DropItems.chosenFileIdentifier(from: exactCsvInfo, rule: textCsv), UTType.commaSeparatedText.identifier)

        // (g) `public.jpeg` and `public.html`, neither opening in place, against `image/*` and `text/plain`
        let jpgHtml = NSItemProvider()
        jpgHtml.registerFileRepresentation(forTypeIdentifier: UTType.jpeg.identifier, fileOptions: [], visibility: .all) { done in done(jpg, false, nil); return nil }
        jpgHtml.registerFileRepresentation(forTypeIdentifier: UTType.html.identifier, fileOptions: [], visibility: .all) { done in done(html, false, nil); return nil }
        let jhInfo = DropItems.explicitInfo(of: jpgHtml)
        XCTAssertEqual(jhInfo.fileCandidates, [UTType.jpeg.identifier])
        XCTAssertFalse(jhInfo.hasText)
        let jhOffer = DropItems.offerItems(of: [jpgHtml], own: nil)
        XCTAssertTrue(DragAccept.offerAccepts(jhOffer, rule: DragAccept.parseDropAcceptBound("image/*").rule, reject: [], localProvenance: false))
        XCTAssertFalse(DragAccept.offerAccepts(jhOffer, rule: DragAccept.parseDropAcceptBound("text/plain").rule, reject: [], localProvenance: false))

        // (h) Only HTML, RTF or flat RTFD, with and without a written `dropAccept`
        for (ut, url) in [(UTType.html, html), (UTType.rtf, rtf), (UTType.flatRTFD, rtf)] {
            let only = fileProvider(url, type: ut)
            XCTAssertEqual(DropItems.kind(of: only), .file(ut.identifier), "omitted reads \(ut.identifier) as LLP 1094.001 does")
            let explicit = DropItems.explicitInfo(of: only)
            XCTAssertTrue(explicit.fileCandidates.isEmpty && !explicit.hasText && !explicit.hasUrl, "explicit excludes \(ut.identifier)")
        }
    }

    func testMarkedExactTxtParentTypesInvariantAndWillAddRecompute() throws {
        let txt = try fixture("note.txt", "hello")
        let (p, _) = makePresenter([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["dragenter", "dragover", "dragleave"]],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["drop"]],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "text/*"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 150.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 200.0, "w": 400.0, "h": 150.0],
        ])
        var parentOver: [String] = []
        p.onClipboard = { id, kind, line in if id == 1 && kind == 71 { parentOver.append(line) } }
        let drops = try drops(p), drag = try target(p)
        let exactTxt = fileProvider(txt, type: .plainText)
        markExact(exactTxt)
        let own = OwnDrag(items: []) {}
        let local = MockLocalDragSession()
        local.localContext = own
        let session = MockDropSession([exactTxt], at: center(try XCTUnwrap(p.views[2])), local: local)
        drops.dropInteraction(interaction, sessionDidEnter: session)
        XCTAssertTrue(drag.frameForTesting())
        XCTAssertTrue(parentOver.last?.hasSuffix("\nnone\n[\"files\",\"text/plain\"]") == true, "\(parentOver)")

        // Over the child whose `dropAccept` is `text/*`, the parent's `e.types` stays `["files","text/plain"]`
        session.point = center(try XCTUnwrap(p.views[3]))
        XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: session).operation, .copy)
        XCTAssertTrue(drag.frameForTesting())
        XCTAssertTrue(parentOver.last?.hasSuffix("\nnone\n[\"files\",\"text/plain\"]") == true, "\(parentOver)")

        // UIKit's `willAdd` adds an `x-exact/landmark` item: `e.types` follows, and nothing reads `session.items`
        let readsBefore = session.reads
        let addedProvider = customProvider("x-exact/landmark", "1016")
        own.add([OwnDrag.LiftedItem(presenterId: ObjectIdentifier(p), nodeId: 99, incarnation: 1, customType: "x-exact/landmark", customData: "1016")])
        drag.localItemsAdded([addedProvider], for: own)
        XCTAssertTrue(drag.frameForTesting())
        XCTAssertEqual(session.reads, readsBefore, "a look reads no session.items")
        XCTAssertTrue(parentOver.last?.hasSuffix("\nnone\n[\"files\",\"text/plain\",\"x-exact/landmark\"]") == true, "\(parentOver)")
    }

    // MARK: 3. Delayed loads through `performDrop:` and a field's `willPerformDrop:`, the 1 MiB budget, rejected items, and the custom window

    func testNineItemDelayedDropThroughPerformDropAndDelegateWillPerformDrop() throws {
        let (p, _) = makePresenter([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "x-exact/landmark"]],
            ["op": "create", "id": 2, "kind": "textarea", "props": ["value": "keep"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 100.0],
        ])
        var delivered: [String] = []
        p.onClipboard = { _, kind, line in if kind == 38 { delivered.append(line) } }
        let drops = try drops(p), drag = try target(p)
        let editor = try XCTUnwrap(p.views[2]?.textArea)

        for useFieldDelegate in [false, true] {
            delivered = []
            let providers = (0..<9).map { HeldProvider("dev.exact.type.landmark", "item-\($0)") }
            let pt = useFieldDelegate ? center(editor) : CGPoint(x: 200, y: 250)
            let session = MockDropSession(providers, at: pt)
            if useFieldDelegate {
                let req = MockTextDropRequest(session)
                let prop = drag.textDroppableView(editor, proposalForDrop: req)
                XCTAssertEqual(prop.operation, .copy)
                XCTAssertEqual(prop.dropPerformer, .delegate)
                drag.textDroppableView(editor, willPerformDrop: req)
            } else {
                drops.dropInteraction(interaction, performDrop: session)
            }
            XCTAssertTrue(providers.allSatisfy(\.requested), "every item's load was asked for before the callback returned (delegate=\(useFieldDelegate))")
            providers.forEach { $0.answer() }
            waitFor("the drop delivers once every load answers (delegate=\(useFieldDelegate))") { delivered.count == 1 }
            XCTAssertEqual(delivered.count, 1)
            XCTAssertTrue(delivered[0].contains("item-8"), "the last item arrived (delegate=\(useFieldDelegate))")
        }
    }

    func testOutOfOrderBudgetAndSixteenRejectedPlusSeventeenthAnd257Boundary() throws {
        let chunk64k = String(repeating: "a", count: 65_536)

        // (a) Loads that finish in reverse order at the 1 MiB budget leave the same items, `0..<16`
        let providersA = (0..<18).map { i in
            HeldProvider("dev.exact.type.landmark", String(repeating: Character(UnicodeScalar(65 + (i % 26))!), count: 65_536))
        }
        let expA = expectation(description: "out-of-order budget")
        let rule = DragAccept.parseDropAcceptBound("x-exact/landmark").rule
        DropItems.read(providersA, rule: rule, reject: [], log: { _ in }) { _, _, _, items, _ in
            XCTAssertEqual(items.map(\.index), Array(0..<16), "the 1 MiB budget fills in index order, whatever order the loads finish in")
            expA.fulfill()
        }
        XCTAssertTrue(providersA.allSatisfy(\.requested), "every item's load was asked for before the read returned")
        providersA.reversed().forEach { $0.answer() }
        wait(for: [expA], timeout: 10)

        // (b) Items of 64 KiB that `dropReject` excludes count nothing against the budget, so the item after them arrives
        var providersB: [NSItemProvider] = (0..<16).map { _ in customProvider("x-exact/landmark", chunk64k) }
        providersB.append(customProvider("x-exact/landmark", "survivor-17"))
        let expB = expectation(description: "16 rejected + 17th")
        DropItems.read(providersB, rule: rule, reject: [chunk64k], log: { _ in }) { _, _, _, items, _ in
            XCTAssertEqual(items.count, 1)
            XCTAssertEqual(items[0].index, 16)
            XCTAssertEqual(items[0].data, "survivor-17")
            expB.fulfill()
        }
        wait(for: [expB], timeout: 10)

        // (c) The custom window's edge: items 0 to 255 match nothing, and item 256 carries a JPEG and `x-exact/landmark`
        let jpg = try fixture("256.jpg", "jpeg")
        var providers257: [NSItemProvider] = (0..<256).map { _ in
            let prov = NSItemProvider()
            prov.registerDataRepresentation(forTypeIdentifier: "com.example.other", visibility: .all) { done in done(Data(), nil); return nil }
            return prov
        }
        let p256 = fileProvider(jpg, type: .jpeg)
        p256.registerDataRepresentation(forTypeIdentifier: "dev.exact.type.landmark", visibility: .all) { done in done(Data("256".utf8), nil); return nil }
        providers257.append(p256)

        let (p, _) = makePresenter([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["drop", "press"], "props": ["dropAccept": "x-exact/landmark", "springload": "true"]],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "files,x-exact/landmark"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 150.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 200.0, "w": 400.0, "h": 150.0],
        ])
        let drops = try drops(p), drag = try target(p)
        let customBtn = try XCTUnwrap(p.views[2])
        let session257 = MockDropSession(providers257, at: center(customBtn))
        XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: session257).operation, .forbidden, "custom data alone at index 256 is forbidden")
        XCTAssertFalse(drag.acceptsActiveDrag(on: customBtn), "custom data at index 256 springs nothing")

        let mixedRule = DragAccept.parseDropAcceptBound("files,x-exact/landmark").rule
        var logs: [String] = []
        let exp257 = expectation(description: "mixed 257")
        DropItems.read(providers257, rule: mixedRule, reject: [], log: { logs.append($0) }) { files, _, _, items, _ in
            XCTAssertEqual(files.map(\.lastPathComponent), ["256.jpg"], "the JPEG at index 256 arrives")
            XCTAssertTrue(items.isEmpty, "the custom data at index 256 is skipped")
            exp257.fulfill()
        }
        wait(for: [exp257], timeout: 10)
        waitFor("the skip past the 256-item limit is logged") { logs.contains { $0.contains("256-item limit") } }
        XCTAssertTrue(logs.contains { $0.contains("256-item limit") }, "the skip is logged: \(logs)")

        // (d) Without a written `dropAccept`, every file and the text after them arrive, past the custom window too
        var legacyProviders: [NSItemProvider] = (0..<256).map { _ in fileProvider(jpg, type: .jpeg) }
        let text257 = NSItemProvider()
        text257.registerObject("tail-text" as NSString, visibility: .all)
        legacyProviders.append(text257)
        let expLegacy = expectation(description: "legacy 257")
        DropItems.read(legacyProviders, rule: .omitted, reject: [], log: { _ in }) { files, text, _, _, _ in
            XCTAssertEqual(files.count, 256)
            XCTAssertEqual(text, "tail-text")
            expLegacy.fulfill()
        }
        wait(for: [expLegacy], timeout: 10)
    }

    // MARK: 4. Nested targets, a flip under a drag held still, and an asynchronous drop's leaves

    func testNestedReleaseDeliversInHandDataFirstAndSkipsAReboundAncestorWhilePending() throws {
        for (pending, skipOuterEnter) in [(false, false), (true, false), (true, true)] {
            let (p, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["dragenter", "dragleave", "drop"]],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["dragenter", "dragleave", "drop"]],
                ["op": "create", "id": 3, "kind": "view", "handlers": ["dragenter", "dragleave", "drop"],
                 "props": ["dropAccept": "text/plain,x-exact/landmark"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "children", "id": 2, "ids": [3]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                ["op": "frame", "id": 2, "x": 10.0, "y": 20.0, "w": 240.0, "h": 240.0],
                ["op": "frame", "id": 3, "x": 30.0, "y": 40.0, "w": 120.0, "h": 120.0],
            ])
            let outer = try XCTUnwrap(p.views[1]), middle = try XCTUnwrap(p.views[2]), inner = try XCTUnwrap(p.views[3])
            let release = center(inner)
            let leaving = pending ? [middle] : [middle, outer]
            let type = pending ? "x-exact/landmark" : "text/plain"
            let expected = leaving.map { DropTarget.line($0, release) + "\n[\"\(type)\"]" }
            var events: [String] = [], leaves: [String] = []
            p.onClipboard = { [unowned p] id, kind, line in
                events.append("\(id):\(kind)")
                if kind == 56 { leaves.append(line) }
                if id == 3 && kind == 55 && skipOuterEnter { outer.props["disabled"] = "true" }
                if id == 2 && kind == 56 {
                    if pending && !skipOuterEnter {
                        outer.incarnation &+= 1
                    } else if !pending {
                        p.apply(wireBatch([["op": "props", "id": 3, "set": ["disabled": "true"]]]))
                    }
                }
            }
            let drag = try target(p)
            if pending {
                let drops = try drops(p)
                let gate = DispatchSemaphore(value: 0)
                let session = MockDropSession([customProvider(type, "42", gate: gate)], at: release)
                p.applying = true
                drops.dropInteraction(interaction, sessionDidEnter: session)
                drops.dropInteraction(interaction, performDrop: session)
                p.applying = false
                p.apply(wireBatch([["op": "props", "id": 1, "set": ["testId": "outer"]]]))
                let released = skipOuterEnter ? ["3:55", "2:55", "2:56"] : ["3:55", "2:55", "1:55", "2:56"]
                XCTAssertEqual(events, released)
                XCTAssertEqual(drag.waiting.keys.map(\.id), [3])
                gate.signal()
                waitFor("the pending drop settles") { drag.waiting.isEmpty }
                XCTAssertEqual(events, released + ["3:38"])
            } else {
                let reply = drag.agentDrag(["drop": [] as [String], "text": "Fuji"], over: inner)
                XCTAssertNil(reply["error"], "\(reply)")
                XCTAssertEqual(events, ["3:55", "2:55", "1:55", "3:38", "2:56", "1:56"])
            }
            _ = drag.agentDrag(["dragleave": true], over: outer)
            XCTAssertEqual(leaves, expected)
        }
    }

    func testNestedCombosStationaryFlipAndAsyncNonOwnerDragleaveParity() throws {
        // (a) Each pairing of a matching or refusing parent and child, flipped by bindings under a drag held still
        do {
            let (p, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["drop", "dragenter", "dragleave"], "props": ["dropAccept": "x-exact/landmark"]],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["drop", "dragenter", "dragleave"], "props": ["dropAccept": "x-exact/landmark"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                ["op": "frame", "id": 2, "x": 20.0, "y": 20.0, "w": 120.0, "h": 120.0],
            ])
            var heard: [String] = []
            p.onClipboard = { id, kind, _ in heard.append("\(id):\(kind)") }
            let drops = try drops(p), drag = try target(p), child = try XCTUnwrap(p.views[2])
            let session = MockDropSession([customProvider("x-exact/landmark", "1")], at: center(child))
            XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: session).operation, .copy)
            XCTAssertEqual(heard, ["2:55"])

            // The parent matches and the child refuses, with no `dragover` handler to report the flip
            heard = []
            p.apply(wireBatch([["op": "props", "id": 2, "set": ["dropAccept": "x-exact/other"]]]))
            XCTAssertTrue(drag.frameForTesting())
            XCTAssertEqual(heard, ["2:56"], "child leaves; parent does not enter")
            XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: session).operation, .forbidden)

            // The parent refuses and the child matches
            heard = []
            p.apply(wireBatch([
                ["op": "props", "id": 1, "set": ["dropAccept": "x-exact/other"]],
                ["op": "props", "id": 2, "set": ["dropAccept": "x-exact/landmark"]],
            ]))
            XCTAssertTrue(drag.frameForTesting())
            XCTAssertEqual(heard, ["2:55"])
            XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: session).operation, .copy)

            // Both refuse
            heard = []
            p.apply(wireBatch([["op": "props", "id": 2, "set": ["dropAccept": "x-exact/other"]]]))
            XCTAssertTrue(drag.frameForTesting())
            XCTAssertEqual(heard, ["2:56"])
            XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: session).operation, .forbidden)
            drops.dropInteraction(interaction, sessionDidEnd: session)
        }

        // (b) An asynchronous drop whose parent's `dragleave` disables the taker, a form `button` or a `view`,
        // hears the parent's leave and then the taker's; one whose parent's leave removes the taker hears the
        // parent's alone. Either way the parent leaves on the turn the drop is taken.
        for (takerKind, removeTaker) in [("button", false), ("view", false), ("button", true)] {
            let (p, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["dragenter", "dragleave"]],
                ["op": "create", "id": 2, "kind": takerKind, "handlers": ["drop", "dragenter", "dragleave"], "props": ["dropAccept": "x-exact/landmark"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                ["op": "frame", "id": 2, "x": 20.0, "y": 20.0, "w": 120.0, "h": 120.0],
            ])
            var heard: [String] = []
            p.onClipboard = { id, kind, _ in
                heard.append("\(id):\(kind)")
                if id == 1 && kind == 56 {
                    if removeTaker {
                        p.apply(wireBatch([["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 2]]))
                    } else {
                        p.apply(wireBatch([["op": "props", "id": 2, "set": ["disabled": "true"]]]))
                    }
                }
            }
            let drops = try drops(p), drag = try target(p), child = try XCTUnwrap(p.views[2])
            let gate = DispatchSemaphore(value: 0)
            let session = MockDropSession([customProvider("x-exact/landmark", "1", gate: gate)], at: center(child))
            drops.dropInteraction(interaction, sessionDidEnter: session)
            heard = []
            drops.dropInteraction(interaction, performDrop: session)
            XCTAssertEqual(heard, ["1:56"], "the parent leaves on the turn the drop is taken (kind=\(takerKind), remove=\(removeTaker))")
            XCTAssertEqual(drag.waiting.keys.map(\.id), [2], "only the taker waits")
            gate.signal()
            waitFor("the gated drop lands") { drag.waiting.isEmpty }
            XCTAssertEqual(heard, removeTaker ? ["1:56"] : ["1:56", "2:56"], "kind=\(takerKind), remove=\(removeTaker)")
        }
    }

    // MARK: 5. The provenance of the app's own drag: two presenters with equal node ids, and an unmount

    func testOwnDragProvenanceTwoPresentersEqualIdsAndUnmount() throws {
        let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        win.makeKeyAndVisible()
        windows.append(win)
        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "handlers": ["drop"],
             "props": ["draggable": "true", "dataTransferType": "x-exact/landmark", "dataTransferData": "1016", "dropAccept": "x-exact/landmark", "dropReject": "1016\n"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
        ]
        let (pA, _) = makePresenter(ops, in: win, frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        let (pB, _) = makePresenter(ops, in: win, frame: CGRect(x: 0, y: 400, width: 400, height: 300))
        let nodeA = try XCTUnwrap(pA.views[1]), nodeB = try XCTUnwrap(pB.views[1])
        let drops = try drops(pA)

        let lifted = try XCTUnwrap(OwnDrag.LiftedItem.capture(nodeA))
        let own = OwnDrag(items: [lifted]) {}
        let local = MockLocalDragSession()
        local.localContext = own
        let session = MockDropSession([customProvider("x-exact/landmark", "1016")], at: center(nodeA), local: local)
        // Over its own source on A the drag is a cancel, not a refusal
        XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: session).operation, .cancel)
        // Over B's node of the same id in another presenter it is forbidden: `dropReject` refuses it there
        session.point = center(nodeB)
        XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: session).operation, .forbidden)

        // With A unmounted during the drag, its snapshot still lets B's `dropReject` refuse it
        pA.apply(wireBatch([["op": "roots", "ids": []], ["op": "destroy", "id": 1]]))
        XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: session).operation, .forbidden)
        drops.dropInteraction(interaction, sessionDidEnd: session)

        // Another app's drag of the same data is a copy over B: a hover reads no other app's data for `dropReject`
        let external = MockDropSession([customProvider("x-exact/landmark", "1016")], at: center(nodeB))
        XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: external).operation, .copy)
        drops.dropInteraction(interaction, sessionDidEnd: external)
    }

    // MARK: 6. A field's text drop proposals on `UITextField` and `UITextView`, and `WindowDrops` across route swaps

    func testThreeStateTextDropDelegateOnBothTextFieldAndTextView() throws {
        for kind in ["input", "textarea"] {
            let (p, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["drop", "dragenter", "dragleave"], "props": ["dropAccept": "x-exact/landmark"]],
                ["op": "create", "id": 2, "kind": kind, "props": ["value": "hello"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
                ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 300.0, "h": 60.0],
            ])
            var heard: [String] = []
            p.onClipboard = { id, k, _ in heard.append("\(id):\(k)") }
            let drag = try target(p)
            let field: UIView & UITextDroppable = try XCTUnwrap(kind == "input" ? p.views[2]?.field : p.views[2]?.textArea)

            // (a) Plain text keeps UIKit's suggested proposal (`.nativeField`), and the drop's leaves go through `fieldDropped`
            let textProv = NSItemProvider()
            textProv.registerObject("plain" as NSString, visibility: .all)
            let textSession = MockDropSession([textProv], at: center(field))
            drag.textDroppableView(field, dropSessionDidEnter: textSession)
            let nativeProp = drag.textDroppableView(field, proposalForDrop: MockTextDropRequest(textSession))
            XCTAssertEqual(nativeProp.dropPerformer, .view, "\(kind): plain text keeps UIKit's performer")
            drag.textDroppableView(field, willPerformDrop: MockTextDropRequest(textSession))

            // (b) A custom drag over the field takes the `.delegate` performer; a binding that refuses it before `willPerformDrop` leaves it undelivered
            let ownFlip = OwnDrag {}
            let localFlip = MockLocalDragSession(); localFlip.localContext = ownFlip
            let flipSession = MockDropSession([customProvider("x-exact/landmark", "1")], at: center(field), local: localFlip)
            let flipProp = drag.textDroppableView(field, proposalForDrop: MockTextDropRequest(flipSession))
            XCTAssertEqual(flipProp.dropPerformer, .delegate, "\(kind)")
            p.apply(wireBatch([["op": "props", "id": 1, "set": ["dropAccept": "x-exact/other"]]]))
            heard = []
            drag.textDroppableView(field, willPerformDrop: MockTextDropRequest(flipSession))
            var flipEnded: Bool?
            ownFlip.ended(taken: true) { flipEnded = $0 }
            XCTAssertEqual(flipEnded, false, "\(kind): the flip leaves the drop undelivered")
            XCTAssertFalse(heard.contains("1:38"))

            // Accept again for the invalidation below
            p.apply(wireBatch([["op": "props", "id": 1, "set": ["dropAccept": "x-exact/landmark"]]]))

            // (c) When `DropTarget.sync()` parks the field's `textDropInteraction` as its node gains `drop`, or a
            // `wireBatch` destroys and rebinds it, the `.ancestor` proposal becomes `.invalidatedDelegate`: it refuses
            // later proposals without going back to UIKit's, and the drop is not delivered.
            for parkByDestroy in [false, true] {
                let ownInv = OwnDrag {}
                let localInv = MockLocalDragSession(); localInv.localContext = ownInv
                let invSession = MockDropSession([customProvider("x-exact/landmark", "2")], at: center(field), local: localInv)
                drag.textDroppableView(field, dropSessionDidEnter: invSession)
                let invProp = drag.textDroppableView(field, proposalForDrop: MockTextDropRequest(invSession))
                XCTAssertEqual(invProp.dropPerformer, .delegate, "\(kind) destroy=\(parkByDestroy)")
                if parkByDestroy {
                    p.apply(wireBatch([["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 2]]))
                } else {
                    try XCTUnwrap(p.views[2]).handlers.insert("drop")
                    p.dragIn?.sync()
                    XCTAssertNil(field.textDropInteraction, "\(kind): UIKit's textDropInteraction is parked")
                }
                // A later proposal for the same drag over the field stays `.invalidatedDelegate`: `.cancel` with the `.delegate` performer, never UIKit's
                let reProp = drag.textDroppableView(field, proposalForDrop: MockTextDropRequest(invSession))
                XCTAssertEqual(reProp.operation, .cancel, "\(kind) destroy=\(parkByDestroy): the invalidated field refuses a later proposal")
                XCTAssertEqual(reProp.dropPerformer, .delegate, "\(kind) destroy=\(parkByDestroy): the invalidated field does not go back to UIKit's performer")
                heard = []
                drag.textDroppableView(field, willPerformDrop: MockTextDropRequest(invSession))
                var invEnded: Bool?
                ownInv.ended(taken: true) { invEnded = $0 }
                XCTAssertEqual(invEnded, false, "\(kind) destroy=\(parkByDestroy): the invalidated proposal leaves the drop undelivered")
                XCTAssertFalse(heard.contains("1:38"))
                if !parkByDestroy {
                    try XCTUnwrap(p.views[2]).handlers.remove("drop")
                    p.dragIn?.sync()
                }
            }
        }
    }

    func testWindowDropsRetainsInteractionAndStationaryDragAcrossZeroPresenterRouteReplacement() throws {
        let (pA, win) = makePresenter([
            ["op": "create", "id": 1, "kind": "button", "handlers": ["press", "drop", "dragenter", "dragleave"],
             "props": ["springload": "true", "dropAccept": "x-exact/landmark"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 60.0],
        ])
        let drops = try drops(pA)
        XCTAssertTrue(win.interactions.contains { ($0 as? UIDropInteraction)?.delegate === drops })
        let pt = CGPoint(x: 50, y: 30)
        let session = MockDropSession([customProvider("x-exact/landmark", "1")], at: pt)
        XCTAssertTrue(drops.dropInteraction(interaction, canHandle: session))
        XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: session).operation, .copy)

        // Destroy every node on route A that listens or declares `springload`, leaving no presenter while the drag is active
        pA.apply(wireBatch([["op": "roots", "ids": []], ["op": "destroy", "id": 1]]))
        XCTAssertTrue(win.interactions.contains { ($0 as? UIDropInteraction)?.delegate === drops }, "the window keeps its UIDropInteraction while the drop session is active")

        // Route B, mounted under the drag held still, hears `dragenter` with no further `sessionDidUpdate`
        let (pB, _) = makePresenter([
            ["op": "create", "id": 2, "kind": "view", "handlers": ["drop", "dragenter"],
             "props": ["dropAccept": "x-exact/landmark"]],
            ["op": "roots", "ids": [2]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 60.0],
        ], in: win)
        var routeBHeard: [String] = []
        pB.onClipboard = { id, kind, _ in routeBHeard.append("\(id):\(kind)") }
        XCTAssertTrue(drops.refindForTesting(), "the joining presenter schedules a look for the drag held still")
        XCTAssertEqual(routeBHeard, ["2:55"], "replacement route hears dragenter without moving the drag")

        // A drag that exits before route C replaces route B does not come back on route C
        drops.dropInteraction(interaction, sessionDidExit: session)
        pB.apply(wireBatch([["op": "roots", "ids": []], ["op": "destroy", "id": 2]]))
        let (pC, _) = makePresenter([
            ["op": "create", "id": 3, "kind": "view", "handlers": ["drop", "dragenter"],
             "props": ["dropAccept": "x-exact/landmark"]],
            ["op": "roots", "ids": [3]],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 200.0, "h": 60.0],
        ], in: win)
        var routeCHeard: [String] = []
        pC.onClipboard = { id, kind, _ in routeCHeard.append("\(id):\(kind)") }
        XCTAssertFalse(drops.refindForTesting(), "an exited drag schedules no look for route C")
        XCTAssertTrue(routeCHeard.isEmpty, "route C hears no dragenter after sessionDidExit")

        // A route swap after the release and before `sessionDidEnd`, such as one a non-owner's `dragleave`
        // makes, does not bring the released drag back on the new route D2
        let (pD1, _) = makePresenter([
            ["op": "create", "id": 10, "kind": "view", "handlers": ["dragenter", "dragleave"]],
            ["op": "create", "id": 11, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "x-exact/landmark"]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "roots", "ids": [10]],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 200.0, "h": 60.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 200.0, "h": 60.0],
        ], in: win)
        var routeD2Heard: [String] = []
        var pD2: Presenter?
        pD1.onClipboard = { id, kind, _ in
            if id == 10 && kind == 56 {
                pD1.apply(wireBatch([["op": "roots", "ids": []], ["op": "destroy", "id": 11], ["op": "destroy", "id": 10]]))
                let (nextP, _) = self.makePresenter([
                    ["op": "create", "id": 12, "kind": "view", "handlers": ["drop", "dragenter"],
                     "props": ["dropAccept": "x-exact/landmark"]],
                    ["op": "roots", "ids": [12]],
                    ["op": "frame", "id": 12, "x": 0.0, "y": 0.0, "w": 200.0, "h": 60.0],
                ], in: win)
                nextP.onClipboard = { nid, nkind, _ in routeD2Heard.append("\(nid):\(nkind)") }
                pD2 = nextP
            }
        }
        let relSession = MockDropSession([customProvider("x-exact/landmark", "9")], at: pt)
        XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: relSession).operation, .copy)
        drops.dropInteraction(interaction, performDrop: relSession)
        XCTAssertNotNil(pD2, "a non-owner's dragleave mounted route D2 before sessionDidEnd")
        XCTAssertFalse(drops.refindForTesting(), "a released drag is not handed to route D2 before sessionDidEnd")
        XCTAssertTrue(routeD2Heard.isEmpty, "route D2 hears no dragenter after the release")
        pD2?.apply(wireBatch([["op": "roots", "ids": []], ["op": "destroy", "id": 12]]))
        drops.dropInteraction(interaction, sessionDidEnd: relSession)
        pC.apply(wireBatch([["op": "roots", "ids": []], ["op": "destroy", "id": 3]]))
        drops.dropInteraction(interaction, sessionDidEnd: session)
        XCTAssertFalse(win.interactions.contains { ($0 as? UIDropInteraction)?.delegate === drops })
    }

    // MARK: 7. Spring loading on a `NodeView`, bar buttons and a `UITab`, and segmented controls that stay authored

    /// A spring-loadable node that hears `dragenter` or `dragover` paints its own hover, so its interaction carries an
    /// effect that draws nothing in place of UIKit's, which darkens the whole view, whether or not it takes drops; a node
    /// that hears neither keeps UIKit's, `drop` or not. A node that takes up or gives up those handlers gets the other
    /// effect at the next sync (LLP 1094.002 D5).
    func testASpringLoadableNodeThatPaintsItsHoverLeavesTheCueToTheApp() throws {
        let (p, _) = makePresenter([
            ["op": "create", "id": 1, "kind": "button", "handlers": ["press", "drop", "dragenter"],
             "props": ["springload": "true", "dropAccept": "x-exact/landmark"]],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press", "dragover"], "props": ["springload": "true"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press", "drop"],
             "props": ["springload": "true", "dropAccept": "x-exact/landmark"]],
            ["op": "create", "id": 4, "kind": "button", "handlers": ["press"], "props": ["springload": "true"]],
            ["op": "roots", "ids": [1, 2, 3, 4]],
            ["op": "frame", "id": 1, "x": 10.0, "y": 10.0, "w": 120.0, "h": 44.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 60.0, "w": 120.0, "h": 44.0],
            ["op": "frame", "id": 3, "x": 10.0, "y": 110.0, "w": 120.0, "h": 44.0],
            ["op": "frame", "id": 4, "x": 10.0, "y": 160.0, "w": 120.0, "h": 44.0],
        ])
        func springs(_ id: UInt32) throws -> [UISpringLoadedInteraction] {
            try XCTUnwrap(p.views[id]).interactions.compactMap { $0 as? UISpringLoadedInteraction }
        }
        func quiet(_ id: UInt32) throws -> Bool { try XCTUnwrap(try springs(id).first).interactionEffect is OwnHoverSpringLoadEffect }
        XCTAssertTrue(try quiet(1), "a drop target that paints its hover draws no spring cue")
        XCTAssertTrue(try quiet(2), "nor does a node that paints its hover and takes no drops")
        XCTAssertFalse(try quiet(3), "a drop target that paints no hover keeps UIKit's effect")
        XCTAssertFalse(try quiet(4), "as does a node that only springs")
        // Node 4 takes up `dragenter`, and node 1 gives it up
        let springOnly = try XCTUnwrap(try springs(4).first)
        try XCTUnwrap(p.views[4]).handlers.insert("dragenter")
        try XCTUnwrap(p.views[1]).handlers.remove("dragenter")
        p.dragIn?.sync()
        XCTAssertEqual(try springs(4).count, 1)
        XCTAssertTrue(try quiet(4))
        XCTAssertFalse(try XCTUnwrap(try springs(4).first) === springOnly)
        XCTAssertEqual(try springs(1).count, 1)
        XCTAssertFalse(try quiet(1))
    }

    func testSpringLoadOrdinaryNodeViewGroupedCellBarButtonsAndTabs() throws {
        // (a) A `NodeView`'s `UISpringLoadedInteraction`, the drags a node that also declares `drop` accepts, and parking
        do {
            let (p, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "button", "handlers": ["press", "drop"],
                 "props": ["springload": "true", "dropAccept": "x-exact/landmark"]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 10.0, "y": 10.0, "w": 120.0, "h": 44.0],
            ])
            let btn = try XCTUnwrap(p.views[1])
            let spring = try XCTUnwrap(btn.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
            let drops = try drops(p), drag = try target(p)
            // A drag the node refuses is not accepted
            let wrong = MockDropSession([customProvider("x-exact/other", "1")], at: center(btn))
            _ = drops.dropInteraction(interaction, sessionDidUpdate: wrong)
            XCTAssertFalse(drag.acceptsActiveDrag(on: btn))
            drops.dropInteraction(interaction, sessionDidEnd: wrong)
            // A drag it matches is
            let right = MockDropSession([customProvider("x-exact/landmark", "1")], at: center(btn))
            _ = drops.dropInteraction(interaction, sessionDidUpdate: right)
            XCTAssertTrue(drag.acceptsActiveDrag(on: btn))
            // Parking takes the interaction off
            drag.parked(btn)
            XCTAssertFalse(btn.interactions.contains { $0 === spring })
            drops.dropInteraction(interaction, sessionDidEnd: right)
        }

        // (b) `HeaderShape` and `BarHosted`: a plain bar button's `isSpringLoaded`, and a hosted bar button that declares `drop`
        do {
            let session = ExactApp.shared.makeSession(label: "bar-spring")
            sessions.append(session)
            let p = session.presenter
            let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
            p.viewport.frame = win.bounds
            win.addSubview(p.viewport)
            win.makeKeyAndVisible()
            windows.append(win)
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "props": ["navigationKey": "home"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["semanticTag": "header"]],
                ["op": "create", "id": 3, "kind": "text", "props": ["text": "Home", "accessibilityRole": "heading"]],
                ["op": "create", "id": 4, "kind": "button", "handlers": ["press"], "props": ["accessibilityLabel": "SpringOnly", "springload": "true"]],
                ["op": "create", "id": 5, "kind": "button", "handlers": ["press", "drop"], "props": ["accessibilityLabel": "DropSpring", "springload": "true", "dropAccept": "x-exact/landmark"]],
                ["op": "children", "id": 2, "ids": [3, 4, 5]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0],
                ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0],
            ]))
            let route = RouteController(try XCTUnwrap(p.views[1]))
            let shape = try XCTUnwrap(HeaderShape(route: try XCTUnwrap(p.views[1]), back: nil, projected: true))
            let plainShape = try XCTUnwrap(shape.trailing.first { $0.id == 4 })
            let dropShape = try XCTUnwrap(shape.trailing.first { $0.id == 5 })
            XCTAssertFalse(plainShape.hosted)
            XCTAssertTrue(plainShape.springload)
            XCTAssertTrue(dropShape.hosted && dropShape.actionable && dropShape.springload)
            let barItems = p.navigationHost.barItems(shape.trailing, route)
            let plainBar = barItems[0], dropBar = barItems[1]
            XCTAssertTrue(plainBar.isSpringLoaded, "a plain bar button that declares springload alone sets isSpringLoaded")
            XCTAssertFalse(dropBar.isSpringLoaded, "the item around the hosted drop button does not spring-load")
            if #available(iOS 26.0, *) {
                XCTAssertFalse(dropBar.hidesSharedBackground, "the hosted button keeps the bar's glass")
            }
            XCTAssertNotNil(dropBar.menuRepresentation, "the hosted button has an overflow menuRepresentation")
            let hostedView = try XCTUnwrap(dropBar.customView)
            XCTAssertEqual(hostedView.interactions.compactMap { $0 as? UISpringLoadedInteraction }.count, 1, "the HostedItemView carries one spring interaction")
            XCTAssertTrue(try XCTUnwrap(p.views[5]).interactions.compactMap { $0 as? UISpringLoadedInteraction }.isEmpty, "the authored NodeView carries none of its own")
        }

        // (c) A hosted bar button that acts springs to its press, a new incarnation through a new interaction only;
        // one whose only command is a pull-down menu keeps its `UIMenu` and does not spring; one that opens a
        // confirmation of button rows still springs, to `MenuHost.openConfirmation` (`ConfirmationAlertIOSTests`)
        do {
            let session = ExactApp.shared.makeSession(label: "bar-menu-drop")
            sessions.append(session)
            let p = session.presenter
            let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
            p.viewport.frame = win.bounds
            win.addSubview(p.viewport)
            win.makeKeyAndVisible()
            windows.append(win)
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "props": ["navigationKey": "home"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["semanticTag": "header"]],
                ["op": "create", "id": 3, "kind": "text", "props": ["text": "Home", "accessibilityRole": "heading"]],
                ["op": "create", "id": 4, "kind": "button", "handlers": ["drop"],
                 "props": ["accessibilityLabel": "Actions", "popovertarget": "act-menu", "springload": "true", "dropAccept": "x-exact/landmark"]],
                ["op": "create", "id": 7, "kind": "button", "handlers": ["drop", "press"],
                 "props": ["accessibilityLabel": "Add", "springload": "true", "dropAccept": "x-exact/landmark"]],
                ["op": "create", "id": 5, "kind": "view", "props": ["id": "act-menu", "popover": "auto", "accessibilityRole": "menu"]],
                ["op": "create", "id": 6, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "menuitem", "accessibilityLabel": "Sort"]],
                ["op": "create", "id": 8, "kind": "button", "handlers": ["drop"],
                 "props": ["accessibilityLabel": "Clear", "popovertarget": "confirm", "springload": "true", "dropAccept": "x-exact/landmark"]],
                ["op": "create", "id": 9, "kind": "view", "props": ["id": "confirm", "popover": "auto", "accessibilityRole": "alertdialog"]],
                ["op": "create", "id": 10, "kind": "button", "handlers": ["press"],
                 "props": ["accessibilityLabel": "Clear All", "popovertarget": "confirm", "popovertargetaction": "hide"]],
                ["op": "children", "id": 5, "ids": [6]],
                ["op": "children", "id": 9, "ids": [10]],
                ["op": "children", "id": 2, "ids": [3, 4, 7, 8]],
                ["op": "children", "id": 1, "ids": [2, 5, 9]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
                ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0],
                ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0],
                ["op": "frame", "id": 8, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0],
                ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 160.0, "h": 80.0],
            ]))
            var pressed: [UInt32] = []
            p.onPress = { pressed.append($0) }
            let route = RouteController(try XCTUnwrap(p.views[1]))
            let shape = try XCTUnwrap(HeaderShape(route: try XCTUnwrap(p.views[1]), back: nil, projected: true))
            let menuDrop = try XCTUnwrap(shape.trailing.first { $0.id == 4 })
            XCTAssertTrue(menuDrop.hosted && menuDrop.actionable && menuDrop.menu)
            func hosted(_ id: UInt32) throws -> (item: UIBarButtonItem, view: UIView) {
                let item = try XCTUnwrap(p.navigationHost.barItems(shape.trailing, route).first { ($0.customView as? HostedItemView)?.node.id == id })
                let view = try XCTUnwrap(item.customView)
                return (item, view)
            }
            let (menuItem, menuView) = try hosted(4)
            let (_, addView) = try hosted(7)
            XCTAssertTrue(menuItem.menuRepresentation is UIMenu, "the hosted drop button keeps its pull-down menu")
            menuView.frame = CGRect(x: 270, y: 20, width: 44, height: 44)
            addView.frame = CGRect(x: 320, y: 20, width: 44, height: 44)
            win.addSubview(menuView)
            win.addSubview(addView)
            win.layoutIfNeeded()
            let drops = try drops(p)
            let addPoint = center(addView)
            let dragSession = MockDropSession([customProvider("x-exact/landmark", "1")], at: addPoint)
            XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: dragSession).operation, .copy)
            let oldSpring = try XCTUnwrap(addView.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
            // A new incarnation of the node gets a new interaction, and a late callback from the old one does nothing
            try XCTUnwrap(p.views[7]).incarnation &+= 1
            _ = try hosted(7)
            let newSpring = try XCTUnwrap(addView.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
            XCTAssertFalse(newSpring === oldSpring, "a new incarnation gets a new spring interaction")
            XCTAssertFalse(p.navigationHost.barHosted.shouldAllowHostedSpringLoad(id: 7, context: MockSpringContext(point: addPoint), interaction: oldSpring))
            p.navigationHost.barHosted.activateHostedSpringLoad(id: 7, context: MockSpringContext(point: addPoint), interaction: oldSpring)
            p.navigationHost.barHosted.activateHostedSpringLoad(id: 7, context: MockSpringContext(point: addPoint), interaction: newSpring)
            waitFor("springing the hosted button presses it, as the bar's queued work does") { !pressed.isEmpty }
            waitForMainQueue()
            XCTAssertEqual(pressed, [7], "once: the old interaction pressed nothing")
            // The pull-down-only button: UIKit opens its menu only from a touch, and Exact paints none in its place
            let menuPoint = center(menuView)
            dragSession.point = menuPoint
            XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: dragSession).operation, .copy)
            let menuSpring = try XCTUnwrap(menuView.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
            XCTAssertFalse(p.navigationHost.barHosted.shouldAllowHostedSpringLoad(id: 4, context: MockSpringContext(point: menuPoint), interaction: menuSpring))
            p.navigationHost.barHosted.activateHostedSpringLoad(id: 4, context: MockSpringContext(point: menuPoint), interaction: menuSpring)
            XCTAssertFalse(p.menus.isOpen(try XCTUnwrap(p.views[5])), "spring loading opens no menu")
            // The confirmation button: its rows are buttons, so its popover is menu-shaped too, but it is a confirmation
            XCTAssertTrue(try XCTUnwrap(p.views[9]).menuShaped)
            let (_, confirmView) = try hosted(8)
            confirmView.frame = CGRect(x: 220, y: 20, width: 44, height: 44)
            win.addSubview(confirmView)
            win.layoutIfNeeded()
            let confirmPoint = center(confirmView)
            dragSession.point = confirmPoint
            XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: dragSession).operation, .copy)
            let confirmSpring = try XCTUnwrap(confirmView.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
            XCTAssertTrue(p.navigationHost.barHosted.shouldAllowHostedSpringLoad(id: 8, context: MockSpringContext(point: confirmPoint), interaction: confirmSpring),
                          "a confirmation springs, menu-shaped or not")
            drops.dropInteraction(interaction, sessionDidEnd: dragSession)
        }

        // (d) The displayed `UITab` alone carries `isSpringLoaded`, and follows the tab's props as they change
        if #available(iOS 18.0, *), let searchPlanPath = ProcessInfo.processInfo.environment["EXACT_SEARCH_TABS_PLAN"] {
            let session = ExactApp.shared.makeSession(label: "uitab-spring")
            sessions.append(session)
            let view = ExactView(session: session)
            let host = UIViewController()
            let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
            win.rootViewController = host
            win.makeKeyAndVisible()
            windows.append(win)
            host.view.addSubview(view)
            view.frame = host.view.bounds
            XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: searchPlanPath)), size: win.bounds.size).error)
            view.layoutIfNeeded()
            waitFor("the tab bar shows its three tabs") { session.presenter.navigationHost.tabController?.tabs.count == 3 }
            let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            let savedTabNode = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "tab-saved" })
            XCTAssertFalse(tabs.tabs[1].isSpringLoaded)
            session.presenter.apply(wireBatch([["op": "props", "id": savedTabNode.id, "set": ["springload": "true"]]]))
            XCTAssertTrue(tabs.tabs[1].isSpringLoaded, "the displayed UITab spring-loads")
            XCTAssertNil(tabs.viewControllers, "the UITabBarController shows UITabs, not viewControllers")
            XCTAssertTrue(savedTabNode.interactions.compactMap { $0 as? UISpringLoadedInteraction }.isEmpty, "the authored tab's NodeView carries no spring interaction of its own")
            session.presenter.apply(wireBatch([["op": "props", "id": savedTabNode.id, "set": ["disabled": "true"]]]))
            XCTAssertFalse(tabs.tabs[1].isSpringLoaded, "a disabled tab does not spring-load")
            session.presenter.apply(wireBatch([["op": "props", "id": savedTabNode.id, "clear": ["disabled"], "set": ["inert": "true"]]]))
            XCTAssertFalse(tabs.tabs[1].isSpringLoaded, "an inert tab does not spring-load")
            session.presenter.apply(wireBatch([["op": "props", "id": savedTabNode.id, "clear": ["inert"], "set": ["springload": "false"]]]))
            XCTAssertFalse(tabs.tabs[1].isSpringLoaded, "springload=false does not spring-load")
        }

        // (e) Neither the page nor the header projects a `UISegmentedControl` when the tablist or a tab declares
        // `springload` or `drop`, and the navigation bar leaves the header and the tablist authored and shown
        do {
            let session = ExactApp.shared.makeSession(label: "seg-header-spring")
            sessions.append(session)
            let p = session.presenter
            let view = ExactView(session: session)
            let host = UIViewController()
            let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
            win.rootViewController = host
            win.makeKeyAndVisible()
            windows.append(win)
            host.view.addSubview(view)
            view.frame = host.view.bounds
            view.layoutIfNeeded()
            p.apply(wireBatch([
                ["op": "create", "id": 100, "kind": "view", "props": ["navigationKey": "seg", "navigationBack": "back"]],
                ["op": "create", "id": 1, "kind": "view", "props": ["navigationKey": "seg"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["semanticTag": "header"]],
                ["op": "create", "id": 10, "kind": "view", "props": ["accessibilityRole": "tablist"]],
                ["op": "create", "id": 11, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab", "springload": "true"]],
                ["op": "create", "id": 12, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab"]],
                ["op": "create", "id": 13, "kind": "text", "props": ["text": "A"]],
                ["op": "create", "id": 14, "kind": "text", "props": ["text": "B"]],
                ["op": "children", "id": 11, "ids": [13]],
                ["op": "children", "id": 12, "ids": [14]],
                ["op": "children", "id": 10, "ids": [11, 12]],
                ["op": "children", "id": 2, "ids": [10]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "children", "id": 100, "ids": [1]],
                ["op": "roots", "ids": [100]],
                ["op": "frame", "id": 100, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 44.0],
                ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 200.0, "h": 36.0],
            ], segments: [segmented(10, [11, 12])]))
            XCTAssertNil(p.segments.control(of: 10), "the page's SegmentsIOS leaves the springload tablist authored")
            let shape = try XCTUnwrap(HeaderShape(route: try XCTUnwrap(p.views[1]), back: "back", projected: true))
            XCTAssertNil(shape.segments, "HeaderShape makes no UISegmentedControl of the springload tablist")
            let tablist = try XCTUnwrap(p.views[10])
            XCTAssertTrue(shape.authored.contains { $0 === tablist }, "the springload tablist stays in shape.authored, so the navigation bar does not hide the header")
            let nav = try XCTUnwrap(p.navigationHost.primaryNavigation, "the navigation stack is mounted and projects the header")
            XCTAssertNil(nav.topViewController?.navigationItem.titleView, "no UISegmentedControl is the title view")
            XCTAssertFalse(try XCTUnwrap(p.views[2]).isHidden, "the navigation bar keeps the header shown for its springload tablist")
            XCTAssertFalse(tablist.isHidden, "the navigation bar keeps the springload tablist shown")
        }
    }

    // MARK: 8. VoiceOver drop points on native controls and fields, the node's ahead of UIKit's

    func testVoiceOverExactFirstDropPointDescriptorsOnControlsAndFields() throws {
        let (p, _) = makePresenter([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "x-exact/landmark", "accessibilityLabel": "DropZone"]],
            ["op": "create", "id": 2, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "Tap"]],
            ["op": "create", "id": 3, "kind": "control", "handlers": ["change"], "props": ["type": "checkbox", "accessibilityRole": "switch", "accessibilityLabel": "Toggle"]],
            ["op": "create", "id": 4, "kind": "control", "props": ["type": "progress", "accessibilityRole": "progressbar", "value": "0.5"]],
            ["op": "create", "id": 5, "kind": "control", "props": ["type": "progress", "accessibilityRole": "progressbar"]],
            ["op": "create", "id": 6, "kind": "input", "props": ["value": "hi"]],
            ["op": "create", "id": 7, "kind": "textarea", "props": ["value": "notes"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6, 7]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 500.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 10.0, "y": 60.0, "w": 60.0, "h": 32.0],
            ["op": "frame", "id": 4, "x": 10.0, "y": 100.0, "w": 160.0, "h": 16.0],
            ["op": "frame", "id": 5, "x": 10.0, "y": 130.0, "w": 32.0, "h": 32.0],
            ["op": "frame", "id": 6, "x": 10.0, "y": 180.0, "w": 200.0, "h": 40.0],
            ["op": "frame", "id": 7, "x": 10.0, "y": 240.0, "w": 200.0, "h": 80.0],
        ])
        let zone = try XCTUnwrap(p.views[1])
        let nativeBtn = try XCTUnwrap(p.controls.controls[2])
        let sw = try XCTUnwrap(p.controls.controls[3])
        let bar = try XCTUnwrap(p.controls.bars[4])
        let spinner = try XCTUnwrap(p.controls.spinners[5])
        let field = try XCTUnwrap(p.views[6]?.field)
        let textArea = try XCTUnwrap(p.views[7]?.textArea)

        // Before any drag, an ancestor whose `dropAccept` names `x-exact/landmark` offers its drop point on the controls and fields
        for view in [nativeBtn as UIView, sw, bar, spinner, field, textArea] {
            XCTAssertTrue(view.accessibilityDropPointDescriptors?.first?.view === zone, "before any drag, \(type(of: view)) offers the zone's drop point")
        }

        // During a custom drag, one the zone matches offers the zone, and one it refuses hides UIKit's with an empty list
        let drops = try drops(p)
        let matching = MockDropSession([customProvider("x-exact/landmark", "1")], at: center(zone))
        _ = drops.dropInteraction(interaction, sessionDidUpdate: matching)
        XCTAssertTrue(sw.accessibilityDropPointDescriptors?.first?.view === zone)
        XCTAssertTrue(field.accessibilityDropPointDescriptors?.first?.view === zone)
        drops.dropInteraction(interaction, sessionDidEnd: matching)

        let wrong = MockDropSession([customProvider("x-exact/other", "1")], at: center(zone))
        _ = drops.dropInteraction(interaction, sessionDidUpdate: wrong)
        XCTAssertEqual(sw.accessibilityDropPointDescriptors?.count, 0, "a refused drag hides UIKit's drop points")
        XCTAssertEqual(spinner.accessibilityDropPointDescriptors?.count, 0)
        drops.dropInteraction(interaction, sessionDidEnd: wrong)

        // Before any drag, a bound refusal (`dropAccept="none"`) hides UIKit's with an empty list too
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["dropAccept": "none"]]]))
        XCTAssertEqual(nativeBtn.accessibilityDropPointDescriptors?.count, 0)
        XCTAssertEqual(sw.accessibilityDropPointDescriptors?.count, 0)
        XCTAssertEqual(bar.accessibilityDropPointDescriptors?.count, 0)
        XCTAssertEqual(spinner.accessibilityDropPointDescriptors?.count, 0)
    }

    // MARK: 9. A nested target under a spring, a release that crosses siblings, gathering across presenters, resolved files, and leave types

    func testSpringRecheckSiblingCrossingCrossPresenterWillAddFileValidationAndLeaveTypes() throws {
        // (a) A springload button yields to a nested `drop` child that refuses the drag, springs nothing for a point off it, and gets a new interaction with a new incarnation
        do {
            let (p, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "button", "handlers": ["press"], "props": ["springload": "true"]],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "x-exact/landmark"]],
                ["op": "create", "id": 3, "kind": "view"],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1, 3]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 120.0],
                ["op": "frame", "id": 2, "x": 100.0, "y": 0.0, "w": 100.0, "h": 120.0],
                ["op": "frame", "id": 3, "x": 0.0, "y": 140.0, "w": 200.0, "h": 120.0],
            ])
            var pressed: [UInt32] = []
            p.onPress = { pressed.append($0) }
            let btn = try XCTUnwrap(p.views[1]), child = try XCTUnwrap(p.views[2]), outside = try XCTUnwrap(p.views[3])
            let drag = try target(p), drops = try drops(p)
            let spring = try XCTUnwrap(drag.springLoad)
            let springInter = try XCTUnwrap(btn.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)

            // Over the nested child that refuses the drag, the button does not spring
            let wrong = MockDropSession([customProvider("x-exact/other", "9")], at: center(child))
            XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: wrong).operation, .forbidden)
            XCTAssertFalse(spring.shouldAllow(springInter, with: MockSpringContext(point: center(child))), "the button yields to the nested drop child that refuses the drag")
            // A point off the button at activation presses nothing
            spring.activate(springInter, context: MockSpringContext(point: center(outside)))
            XCTAssertTrue(pressed.isEmpty, "a point off the button presses nothing")
            // Over the button's own area, its left half, the button springs and is pressed
            let ownPt = btn.convert(CGPoint(x: 25, y: 60), to: nil)
            wrong.point = ownPt
            _ = drops.dropInteraction(interaction, sessionDidUpdate: wrong)
            XCTAssertTrue(spring.shouldAllow(springInter, with: MockSpringContext(point: ownPt)))
            spring.activate(springInter, context: MockSpringContext(point: ownPt))
            XCTAssertEqual(pressed, [1])
            // A new incarnation gets a new `UISpringLoadedInteraction`
            btn.incarnation &+= 1
            drag.sync()
            let recreated = try XCTUnwrap(btn.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
            XCTAssertFalse(recreated === springInter, "a new incarnation gets a new UISpringLoadedInteraction")
            drops.dropInteraction(interaction, sessionDidEnd: wrong)
        }

        // (b) A release that crosses from sibling A to B: A's `dragleave` disables B, but B's load has started before it runs
        do {
            let (p, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "view"],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["dragenter", "dragleave"]],
                ["op": "create", "id": 3, "kind": "button", "handlers": ["drop", "dragenter", "dragleave"], "props": ["dropAccept": "x-exact/landmark"]],
                ["op": "children", "id": 1, "ids": [2, 3]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 180.0, "h": 200.0],
                ["op": "frame", "id": 3, "x": 200.0, "y": 0.0, "w": 180.0, "h": 200.0],
            ])
            var order: [String] = []
            p.onClipboard = { id, kind, _ in
                order.append("\(id):\(kind)")
                if id == 2 && kind == 56 {
                    p.apply(wireBatch([["op": "props", "id": 3, "set": ["disabled": "true"]]]))
                }
            }
            let drops = try drops(p), sibA = try XCTUnwrap(p.views[2]), sibB = try XCTUnwrap(p.views[3])
            let prov = HeldProvider("dev.exact.type.landmark", "ok")
            prov.onRequest = { order.append("load-started") }
            let session = MockDropSession([prov], at: center(sibA))
            drops.dropInteraction(interaction, sessionDidEnter: session)
            order = []
            session.point = center(sibB)
            drops.dropInteraction(interaction, performDrop: session)
            XCTAssertEqual(order, ["3:55", "load-started", "2:56"], "B enters and starts its load before A's dragleave disables it")
            let drag = try target(p)
            XCTAssertFalse(drag.waiting.isEmpty, "B's drop waits for its load")
            prov.answer()
            waitFor("B's load lands") { drag.waiting.isEmpty }
            XCTAssertEqual(order, ["3:55", "load-started", "2:56", "3:56"], "B, disabled before its load landed, hears no drop and the dragleave the failed drop owes it")
        }

        // (c) Gathering with `willAdd` across presenters, through each presenter's own `DragSources`
        do {
            let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
            win.makeKeyAndVisible()
            windows.append(win)
            let (pA, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["dragstart", "dragend"],
                 "props": ["draggable": "true", "dataTransferType": "x-exact/landmark", "dataTransferData": "1016"]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 150.0],
            ], in: win, frame: CGRect(x: 0, y: 0, width: 400, height: 250))
            let (pB, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["dragstart", "dragend"],
                 "props": ["draggable": "true", "dataTransferType": "x-exact/landmark", "dataTransferData": "1017"]],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["drop", "dragenter", "dragleave"],
                 "props": ["dropAccept": "x-exact/landmark", "dropReject": "1016\n1017\n"]],
                ["op": "roots", "ids": [1, 2]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 120.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 140.0, "w": 300.0, "h": 120.0],
            ], in: win, frame: CGRect(x: 0, y: 300, width: 400, height: 300))

            var eventsB: [String] = []
            pB.onClipboard = { id, kind, _ in eventsB.append("\(id):\(kind)") }
            let nodeA = try XCTUnwrap(pA.views[1]), nodeB = try XCTUnwrap(pB.views[1]), targetB = try XCTUnwrap(pB.views[2])
            let dsA = try XCTUnwrap(pA.dragOut as? DragSources), dsB = try XCTUnwrap(pB.dragOut as? DragSources)
            let interA = try XCTUnwrap(nodeA.interactions.compactMap { $0 as? UIDragInteraction }.first)
            let interB = try XCTUnwrap(nodeB.interactions.compactMap { $0 as? UIDragInteraction }.first)

            let local = MockLocalDragSession()
            let initial = dsA.dragInteraction(interA, itemsForBeginning: local)
            XCTAssertEqual(initial.count, 1)
            local.items = initial
            dsA.dragInteraction(interA, sessionWillBegin: local)
            let own = try XCTUnwrap(local.localContext as? OwnDrag)

            // Presenter B adds nodeB through `itemsForAddingTo` and `willAdd`, which UIKit calls on each delegate
            let added = dsB.dragInteraction(interB, itemsForAddingTo: local, withTouchAt: CGPoint(x: 50, y: 50))
            XCTAssertEqual(added.count, 1)
            local.items.append(contentsOf: added)
            dsA.dragInteraction(interA, session: local, willAdd: added, for: interB)
            dsB.dragInteraction(interB, session: local, willAdd: added, for: interB)
            XCTAssertEqual(own.items.count, 2, "willAdd across presenters registers the snapshot once")

            // targetB's `dropReject` refuses the gathered items, 1016 and 1017 alike
            let drops = try drops(pB)
            let dropSess = MockDropSession(local.items.map(\.itemProvider), at: center(targetB), local: local)
            XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: dropSess).operation, .forbidden)
            drops.dropInteraction(interaction, sessionDidEnd: dropSess)

            waitFor("presenter B's source hears its dragstart") { eventsB.contains("1:69") }
            XCTAssertTrue(eventsB.contains("1:69"), "the node presenter B added hears dragstart: \(eventsB)")
            dsA.dragInteraction(interA, session: local, didEndWith: .cancel)
            waitFor("presenter B's source hears its dragend") { eventsB.contains("1:70") }
            XCTAssertTrue(eventsB.contains("1:70"), "the node presenter B added hears dragend: \(eventsB)")
        }

        // (d) `loadFileRepresentation`'s file checked against `image/jpeg` as it resolves: a PDF advertised as a JPEG and
        // a file with no type or extension are refused, and the real JPEG beside them arrives
        do {
            let fakePdf = try fixture("spoofed.pdf", "%PDF-1.4")
            let untyped = try fixture("mystery", "\u{01}\u{02}\u{03}")
            let realJpg = try fixture("real.jpg", "jpeg")
            let spoofed = MismatchedFileProvider(advertised: .jpeg, returns: fakePdf)
            let untypedProv = MismatchedFileProvider(advertised: .jpeg, returns: untyped)
            let valid = fileProvider(realJpg, type: .jpeg)
            let jpegRule = DragAccept.parseDropAcceptBound("image/jpeg").rule

            let expOnlySpoofed = expectation(description: "spoofed only")
            DropItems.read([spoofed, untypedProv], rule: jpegRule, log: { _ in }) { files, _, _, _, _ in
                XCTAssertTrue(files.isEmpty, "image/jpeg refuses the resolved .pdf and the untyped file")
                expOnlySpoofed.fulfill()
            }
            wait(for: [expOnlySpoofed], timeout: 5)

            let expMixed = expectation(description: "mixed spoofed + untyped + valid")
            DropItems.read([spoofed, untypedProv, valid], rule: jpegRule, log: { _ in }) { files, _, _, _, _ in
                XCTAssertEqual(files.map(\.lastPathComponent), ["real.jpg"], "the real JPEG beside them arrives")
                expMixed.fulfill()
            }
            wait(for: [expMixed], timeout: 5)
        }

        // (f) The refusal of a bound `dropAccept="none,files"` is logged once for each change
        if let wirePlanPath = ProcessInfo.processInfo.environment["EXACT_DRAG_WIRE_PLAN"] {
            let session = ExactApp.shared.makeSession(label: "ios-refusal-log")
            sessions.append(session)
            XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: wirePlanPath)), size: CGSize(width: 300, height: 200)).error)
            let targetNode = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "target" })
            session.presenter.apply(wireBatch([["op": "props", "id": targetNode.id, "set": ["dropAccept": "none,files"]]]))
            let j1 = session.agent(#"{"op":"logs","since":0}"#)
            XCTAssertTrue(j1.contains("dropAccept: refused"), "the bound dropAccept's refusal is logged: \(j1)")
            let c1 = j1.components(separatedBy: "dropAccept: refused").count - 1
            session.presenter.dragIn?.sync()
            let c2 = session.agent(#"{"op":"logs","since":0}"#).components(separatedBy: "dropAccept: refused").count - 1
            XCTAssertEqual(c2, c1, "an unchanged bound dropAccept logs its refusal no more")
        }

        // (e) A node that hears `dragenter` and `dragleave` but not `dragover` has the gathered items' types in a `dragleave` right after `localItemsAdded`
        do {
            let (p, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["dragenter", "dragleave"]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ])
            var leaves: [String] = []
            p.onClipboard = { id, kind, line in if id == 1 && kind == 56 { leaves.append(line) } }
            let drops = try drops(p), drag = try target(p), box = try XCTUnwrap(p.views[1])
            let own = OwnDrag(items: []) {}
            let local = MockLocalDragSession(); local.localContext = own
            let textProv = NSItemProvider(); textProv.registerObject("hi" as NSString, visibility: .all)
            let session = MockDropSession([textProv], at: center(box), local: local)
            drops.dropInteraction(interaction, sessionDidEnter: session)
            let customProv = customProvider("x-exact/landmark", "99")
            own.add([OwnDrag.LiftedItem(presenterId: ObjectIdentifier(p), nodeId: 9, incarnation: 1, customType: "x-exact/landmark", customData: "99")])
            drag.localItemsAdded([customProv], for: own)
            // End before any hover frame runs
            drops.dropInteraction(interaction, sessionDidEnd: session)
            XCTAssertEqual(leaves.count, 1)
            XCTAssertTrue(leaves[0].hasSuffix("\n[\"text/plain\",\"x-exact/landmark\"]"), "the dragleave carries the gathered items' types: \(leaves)")
        }
    }

    func testMixedGatherBindingAgentCustomIndicesAndDisabledVoiceOverAncestor() throws {
        // 1. Exact's text at index 0, another app's item at 1 and Exact's rejected landmark at 2, gathered with
        // `willAdd`: the snapshot found by provider lets `WindowDrops` and `SpringLoadIOS` both refuse landmark 1016
        do {
            let (p, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "view", "props": ["draggable": "true", "dataTransferText": "hi"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["draggable": "true", "dataTransferType": "x-exact/landmark", "dataTransferData": "1016"]],
                ["op": "create", "id": 3, "kind": "button", "handlers": ["drop", "press"], "props": ["dropAccept": "x-exact/landmark", "dropReject": "1016\n", "springload": "true"]],
                ["op": "roots", "ids": [1, 2, 3]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 80.0, "h": 40.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 50.0, "w": 80.0, "h": 40.0],
                ["op": "frame", "id": 3, "x": 0.0, "y": 110.0, "w": 160.0, "h": 60.0],
            ])
            let n1 = try XCTUnwrap(p.views[1]), n2 = try XCTUnwrap(p.views[2]), btn = try XCTUnwrap(p.views[3])
            let ds = try XCTUnwrap(p.dragOut as? DragSources), drops = try drops(p)
            let i1 = try XCTUnwrap(n1.interactions.compactMap { $0 as? UIDragInteraction }.first)
            let i2 = try XCTUnwrap(n2.interactions.compactMap { $0 as? UIDragInteraction }.first)
            let local = MockLocalDragSession()
            let first = ds.dragInteraction(i1, itemsForBeginning: local)
            local.items = first
            ds.dragInteraction(i1, sessionWillBegin: local)
            let nativeProv = NSItemProvider(); nativeProv.registerObject("native" as NSString, visibility: .all)
            local.items.append(UIDragItem(itemProvider: nativeProv))
            let added = ds.dragInteraction(i2, itemsForAddingTo: local, withTouchAt: CGPoint(x: 20, y: 20))
            local.items.append(contentsOf: added)
            ds.dragInteraction(i1, session: local, willAdd: added, for: i2)
            let sess = MockDropSession(local.items.map(\.itemProvider), at: center(btn), local: local)
            XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: sess).operation, .forbidden)
            let spring = try XCTUnwrap(btn.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
            XCTAssertFalse(spring.interactionBehavior.shouldAllow(spring, with: MockSpringContext(point: center(btn))))
            drops.dropInteraction(interaction, sessionDidEnd: sess)
            ds.dragInteraction(i1, session: local, didEndWith: .cancel)
        }
        // 2. The agent's drag of a file and an item delivers the item at index 1, and reads custom data from the first 256 items only
        do {
            let f = try fixture("a.txt", "a")
            let (p, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "files,text/plain,x-exact/landmark"]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ])
            var payloads: [String] = []
            p.onClipboard = { _, kind, line in if kind == 38 { payloads.append(line) } }
            let box = try XCTUnwrap(p.views[1]), drag = try target(p)
            let res = drag.agentDrag(["drop": [f.path], "items": [["type": "x-exact/landmark", "data": "42"]]], over: box)
            XCTAssertNil(res["error"], "\(res)")
            XCTAssertTrue(payloads.last?.contains(#"[1,"x-exact/landmark","42"]"#) == true, "the custom item carries index 1: \(payloads)")
            let cut = drag.agentDrag(["drop": Array(repeating: f.path, count: 256), "text": "ok", "items": [["type": "x-exact/landmark", "data": "99"]]], over: box)
            XCTAssertNil(cut["error"], "\(cut)")
            XCTAssertTrue(payloads.last?.contains(#""ok""#) == true && payloads.last?.contains(#""99""#) == false, "the item at index 257 is outside the custom window: \(payloads)")
        }
        // 3. VoiceOver's drop point passes over a disabled `drop` child to its enabled `drop` parent
        do {
            let (p, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "files", "accessibilityLabel": "Parent"]],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["drop"], "props": ["disabled": "true", "dropAccept": "files"]],
                ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 120.0],
                ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 100.0, "h": 60.0],
            ])
            let parent = try XCTUnwrap(p.views[1]), child = try XCTUnwrap(p.views[2])
            let desc = try XCTUnwrap(child.accessibilityDropPointDescriptors)
            XCTAssertEqual(desc.count, 1)
            XCTAssertTrue(desc[0].view === parent && desc[0].attributedName.string == "Parent")
        }
    }

    func testItemsGatheredIntoAHeldHoverKeepTheirProvidersSnapshots() throws {
        let (p, _) = makePresenter([
            ["op": "create", "id": 1, "kind": "view", "props": ["draggable": "true", "dataTransferText": "hi"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["draggable": "true", "dataTransferType": "x-exact/landmark", "dataTransferData": "1016"]],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "x-exact/landmark", "dropReject": "1016\n"]],
            ["op": "roots", "ids": [1, 2, 3]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 80.0, "h": 40.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 50.0, "w": 80.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 110.0, "w": 160.0, "h": 60.0],
        ])
        let n1 = try XCTUnwrap(p.views[1]), n2 = try XCTUnwrap(p.views[2]), box = try XCTUnwrap(p.views[3])
        let ds = try XCTUnwrap(p.dragOut as? DragSources), drops = try drops(p)
        let i1 = try XCTUnwrap(n1.interactions.compactMap { $0 as? UIDragInteraction }.first)
        let i2 = try XCTUnwrap(n2.interactions.compactMap { $0 as? UIDragInteraction }.first)
        let local = MockLocalDragSession()
        local.items = ds.dragInteraction(i1, itemsForBeginning: local)
        ds.dragInteraction(i1, sessionWillBegin: local)
        let held = MockDropSession(local.items.map(\.itemProvider), at: center(box), local: local)
        XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: held).operation, .forbidden)
        let nativeProvider = NSItemProvider(); nativeProvider.registerObject("native" as NSString, visibility: .all)
        let native = UIDragItem(itemProvider: nativeProvider)
        local.items.append(native)
        ds.dragInteraction(i1, session: local, willAdd: [native], for: UIDragInteraction(delegate: ds))
        let added = ds.dragInteraction(i2, itemsForAddingTo: local, withTouchAt: CGPoint(x: 20, y: 20))
        local.items.append(contentsOf: added)
        ds.dragInteraction(i1, session: local, willAdd: added, for: i2)
        let offer = try target(p).offer
        XCTAssertEqual(offer.items.count, 3)
        XCTAssertEqual(offer.items[2].localCustomData?.data, "1016", "the landmark after a native item keeps its own snapshot")
        let (rule, reject, _) = DragAccept.rule(of: box.props)
        XCTAssertFalse(offer.accepts(rule: rule, reject: reject), "the held hover still refuses the rejected landmark")
        drops.dropInteraction(interaction, sessionDidEnd: held)
        ds.dragInteraction(i1, session: local, didEndWith: .cancel)
    }

    func testAgentItemsWithInvalidValuesKeepTheirPhysicalIndex() throws {
        let f = try fixture("a.txt", "a")
        let (p, _) = makePresenter([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "files,text/plain,x-exact/landmark"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
        ])
        var payloads: [String] = []
        p.onClipboard = { _, kind, line in if kind == 38 { payloads.append(line) } }
        let box = try XCTUnwrap(p.views[1]), drag = try target(p)
        let oversized = ["type": "x-exact/landmark", "data": String(repeating: "x", count: DragAccept.maxCustomDataBytes + 1)]
        let mixed = drag.agentDrag(["drop": [f.path], "items": [["type": "x-exact/Bad", "data": "1"], oversized, ["type": "x-exact/landmark", "data": "seven"]]], over: box)
        XCTAssertNil(mixed["error"], "\(mixed)")
        XCTAssertTrue(payloads.last?.contains(#"[3,"x-exact/landmark","seven"]"#) == true, "\(payloads)")
        // After a file and the words, two values of one type keep their places, the empty one too
        let twoOfOne = drag.agentDrag(["drop": [f.path], "text": "ok", "items": [["type": "x-exact/landmark", "data": ""], ["type": "x-exact/landmark", "data": "7"]]], over: box)
        XCTAssertNil(twoOfOne["error"], "\(twoOfOne)")
        XCTAssertTrue(payloads.last?.contains(#"[[2,"x-exact/landmark",""],[3,"x-exact/landmark","7"]]"#) == true, "\(payloads)")
        let sent = payloads.count
        let cut = drag.agentDrag(["drop": Array(repeating: f.path, count: 254), "text": "cut", "items": [oversized, ["type": "x-exact/landmark", "data": "past"]]], over: box)
        XCTAssertNil(cut["error"], "\(cut)")
        XCTAssertEqual(payloads.count, sent + 1, "the boundary drop is one drop")
        XCTAssertTrue(payloads.last?.contains(#""cut""#) == true && payloads.last?.hasSuffix(",[]]") == true, "the valid item at index 256 is past the custom window: \(payloads)")
        for items in [[["type": "x-exact/landmark"]], ["x-exact/landmark=7"]] as [Any] {
            let malformed = drag.agentDrag(["drop": [f.path], "text": "ok", "items": items], over: box)
            XCTAssertEqual(malformed["malformed"] as? Bool, true, "\(malformed)")
        }
    }

    func testChromeDropHandlerIndexTracksNodePoolReuse() throws {
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["drop", "dragover"], "props": ["dropAccept": "text", "springload": "true"]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
        ]))
        XCTAssertTrue(p.chrome.dropHandlerIDs.contains(2))
        XCTAssertTrue(p.chrome.dragoverHandlerIDs.contains(2))
        XCTAssertTrue(p.chrome.ids("dropAccept").contains(2))
        XCTAssertTrue(p.chrome.ids("springload").contains(2))
        // Destroy & recreate with identical handlers (exercises NodePool rebinding).
        p.apply(wireBatch([["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 2]]))
        XCTAssertFalse(p.chrome.dropHandlerIDs.contains(2))
        XCTAssertFalse(p.chrome.dragoverHandlerIDs.contains(2))
        p.apply(wireBatch([
            ["op": "create", "id": 3, "kind": "view", "handlers": ["drop", "dragover"], "props": ["dropAccept": "text"]],
            ["op": "children", "id": 1, "ids": [3]],
        ]))
        XCTAssertTrue(p.chrome.dropHandlerIDs.contains(3))
        XCTAssertTrue(p.chrome.dragoverHandlerIDs.contains(3))
        XCTAssertTrue(p.chrome.ids("dropAccept").contains(3))
    }
}
#endif
