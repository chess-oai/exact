// #2789 item 3: an inline atom declared `role="none"` is a token that only
// shows — drawn as a pill, read once as part of the field's or text's value,
// with no separate button/link accessibility stop and no `atompress`, while
// a press in the editor still selects it.
import XCTest
@testable import ExactKit
@testable import ExactMarkdown

private let mixedKinds = #"[{"name":"mention","prefix":"@","role":"none"},{"name":"citation","link":"cite:"}]"#
private let passiveKinds = #"[{"name":"mention","prefix":"@","role":"none"}]"#
private let citeSource = "[Quote](cite:1)"
private let mixedText = "Hi @a and " + citeSource + " ok"
private let passiveText = "Hi @a ok"
private let mixedFaces = #"[{"source":"@a","label":"Alice","icon":"","title":"Member Alice"},{"source":"[Quote](cite:1)","label":"A quote","icon":"","title":"Cited"}]"#
private let passiveFaces = #"[{"source":"@a","label":"Alice","icon":"","title":"Member Alice"}]"#
private let mentionRange = NSRange(location: 3, length: 2)
private let citeRange = NSRange(location: 10, length: (citeSource as NSString).length)

#if os(macOS)
import AppKit

final class InlineAtomRoleNoneMacTests: XCTestCase {
    private var sessions: [ExactSession] = []
    private var windows: [NSWindow] = []

    override func setUp() { super.setUp(); ExactMarkdown.install() }
    override func tearDown() {
        sessions.forEach { $0.destroy() }; sessions = []
        windows.forEach { $0.close() }; windows = []
        super.tearDown()
    }

    private func compile(_ source: String) throws -> Data {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        try source.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"], "build.mjs --test sets EXACT_CONTRACT"))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        let errors = Pipe()
        compiler.standardError = errors
        try compiler.run()
        let said = String(decoding: errors.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0, said)
        return try Data(contentsOf: dir.appendingPathComponent("app.plan"))
    }

    private func pressedSlot(_ session: ExactSession) -> String? {
        let reply = try? JSONSerialization.jsonObject(with: Data(session.agent(#"{"op":"state"}"#).utf8)) as? [String: Any]
        return (reply?["slots"] as? [String: Any])?["pressed"] as? String
    }

    private func boot(_ contractSource: String) throws -> (ExactSession, NSWindow) {
        _ = NSApplication.shared
        let size = CGSize(width: 480, height: 320)
        let session = ExactApp.shared.makeSession(label: "atom-role-none")
        sessions.append(session)
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        windows.append(window)
        let view = ExactView(session: session)
        view.frame = NSRect(origin: .zero, size: size)
        window.contentView = view
        XCTAssertNil(session.boot(plan: try compile(contractSource), size: size).error)
        waitForMainQueue("boot turn")
        return (session, window)
    }

    func testRoleNoneAtomDrawsPillReadsOnceSelectsWithoutAtompressAndHasNoButtonElement() throws {
        let app = """
        atom mention prefix="@" role="none"
        atom citation link="cite:"
        component App
          state draft = "Hi @a and [Quote](cite:1) ok"
          state pressed = ""
          derive faces = [AtomFace(source="@a", label="Alice", icon="", title="Member Alice", color="", backgroundColor="", direction="", ariaLabel=""), AtomFace(source="[Quote](cite:1)", label="A quote", icon="", title="Cited", color="", backgroundColor="", direction="", ariaLabel="")]
          action edit(v: string)
            draft = v
          action onAtom(e: AtomEvent)
            pressed = pressed + e.kind + ":" + e.source + ";"
          view
            column width=480 height=320
              textarea value=draft input=edit markup="markdown" atoms="mention citation" atomFaces=faces atompress=onAtom testId="editor" width=440 height=100
              text draft markup="markdown" atoms="mention citation" atompress=onAtom atomFaces=faces testId="reader" width=440
        """
        let (session, window) = try boot(app)
        let editorNode = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "editor" })
        let field = try XCTUnwrap(editorNode.textArea as? TextArea)
        editorNode.restyleMarkup()
        field.atomsChanged()
        let frames = field.atomFrames()
        XCTAssertEqual(frames.map(\.atom.kind), ["mention", "citation"], "both pills lay out")
        XCTAssertEqual(frames.map(\.atom.role), ["none", "button"])
        XCTAssertEqual(field.accessibilityValue(), "Hi Alice and A quote ok", "read once as part of the field's value")
        XCTAssertEqual(field.accessibilityAttributedString(for: NSRange(location: 0, length: (mixedText as NSString).length))?.string, "Hi Alice and A quote ok")

        // Only the interactive `button` atom gets an accessibility stop; `role="none"` gets none.
        XCTAssertEqual(field.atomElements.map(\.atom.kind), ["citation"])
        let host = try XCTUnwrap(editorNode.atomHost)
        let walked = (Presenter.navigationOrder(host) ?? []).compactMap { $0 as? AtomElement }
        XCTAssertEqual(walked.map(\.atom.kind), ["citation"])
        let scoped = session.presenter.axElements(roots: [window.contentView!], scope: [editorNode.id])["elements"] as? [[String: Any]] ?? []
        XCTAssertFalse(scoped.contains { $0["name"] as? String == "Alice" }, "role=none is not exposed as an ax element: \(scoped)")
        XCTAssertTrue(scoped.contains { $0["name"] as? String == "A quote" }, "button atom stays exposed: \(scoped)")
        let mentionScreen = window.convertPoint(toScreen: field.convert(CGPoint(x: frames[0].frame.midX, y: frames[0].frame.midY), to: nil))
        XCTAssertNil(field.atomElement(atScreen: mentionScreen), "no accessibility button under a role=none pill")

        // Pressing the `role="none"` atom selects it whole and raises no `atompress`.
        XCTAssertTrue(field.pressAtom(mentionRange))
        XCTAssertEqual(field.selectedRange(), mentionRange)
        waitForMainQueue("any atompress for role=none")
        XCTAssertEqual(pressedSlot(session), "", "role=none raises no atompress")

        // Pressing the `role="button"` atom selects it and raises `atompress`.
        XCTAssertTrue(field.pressAtom(citeRange))
        XCTAssertEqual(field.selectedRange(), citeRange)
        waitFor("button atompress runs") { self.pressedSlot(session) == "citation:[Quote](cite:1);" }

        // Reader: only the `button` atom is an accessible stop; `role="none"` is excluded and never fires `atompress`.
        let readerNode = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "reader" })
        XCTAssertEqual(readerNode.readerAtomRuns().map(\.label), ["A quote"])
        XCTAssertEqual(readerNode.readerAtomElements().count, 1)
        let passiveFrame = try XCTUnwrap(readerNode.readerAtomFrame(mentionRange.location, NSMaxRange(mentionRange)))
        XCTAssertGreaterThan(passiveFrame.width, 0, "rangeFrame still locates a role=none reader pill")
        let passivePt = CGPoint(x: passiveFrame.midX, y: passiveFrame.midY)
        XCTAssertNil(readerNode.inlineLinkTarget(at: passivePt), "role=none reader pill is not an interactive link target")
        let passiveHref = try XCTUnwrap(readerNode.paragraphSpec().runs.first { NodeView.isPassiveReaderAtom($0.href) }?.href)
        XCTAssertTrue(readerNode.pressReaderAtom(passiveHref), "swallows exact-atom: scheme without following")
        waitForMainQueue("any reader atompress for role=none")
        XCTAssertEqual(pressedSlot(session), "citation:[Quote](cite:1);", "reader role=none raises no atompress")
    }

    func testEditorAndReaderWithOnlyRoleNoneAtomsHaveNoAtomElementsYetTrackVisualPills() throws {
        let app = """
        atom mention prefix="@" role="none"
        component App
          state draft = "Hi @a ok"
          state pressed = ""
          derive faces = [AtomFace(source="@a", label="Alice", icon="", title="Member Alice", color="", backgroundColor="", direction="", ariaLabel="")]
          action edit(v: string)
            draft = v
          action onAtom(e: AtomEvent)
            pressed = e.source
          view
            column width=480 height=240
              textarea value=draft input=edit markup="markdown" atoms="mention" atomFaces=faces atompress=onAtom testId="editor" width=440 height=80
              text draft markup="markdown" atoms="mention" atomFaces=faces atompress=onAtom testId="reader" width=440
        """
        let (session, _) = try boot(app)
        let editorNode = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "editor" })
        let field = try XCTUnwrap(editorNode.textArea as? TextArea)
        editorNode.restyleMarkup()
        field.atomsChanged()
        XCTAssertTrue(field.hasAtoms, "still tracks visual pills for look/tooltip updates")
        XCTAssertTrue(field.atomElements.isEmpty)
        XCTAssertEqual(field.accessibilityValue(), "Hi Alice ok")
        XCTAssertTrue(field.pressAtom(mentionRange))
        XCTAssertEqual(field.selectedRange(), mentionRange)
        waitForMainQueue("no atompress")
        XCTAssertEqual(pressedSlot(session), "")

        let readerNode = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "reader" })
        XCTAssertFalse(readerNode.hasReaderAtoms)
        XCTAssertTrue(readerNode.readerAtomElements().isEmpty)
        XCTAssertEqual(readerNode.accessibilityLabel(), "Hi Alice ok")
    }
}
#else
import UIKit

final class InlineAtomRoleNoneIOSTests: XCTestCase {
    private var window: UIWindow!
    private var session: ExactSession?

    override func setUp() { super.setUp(); ExactMarkdown.install() }
    override func tearDown() { session?.destroy(); session = nil; super.tearDown() }

    private func mount(_ text: String, kinds: String, faces: String) -> (Presenter, NodeView, TextArea, NodeView) {
        let made = ExactApp.shared.makeSession(label: "atom-role-none-ios")
        session = made
        let p = made.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 420, height: 300))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "textarea", "props": ["id": "editor", "value": text, "markup": "markdown", "atoms": kinds, "atomFaces": faces], "handlers": ["input", "atompress"]],
            ["op": "create", "id": 3, "kind": "text", "props": ["id": "reader", "text": text, "markup": "markdown", "atoms": kinds, "atomFaces": faces], "handlers": ["atompress"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 420.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 100.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 120.0, "w": 400.0, "h": 60.0],
        ]))
        let editor = p.views[2]!, field = editor.textArea as! TextArea
        let reader = p.views[3]!
        _ = field.becomeFirstResponder()
        editor.restyleMarkup()
        field.atomsChanged()
        reader.updateTextAccessibility()
        return (p, editor, field, reader)
    }

    func testRoleNoneAtomOmitsButtonElementAndKeepsSelectionOnIOS() throws {
        let (_, editor, field, reader) = mount(mixedText, kinds: mixedKinds, faces: mixedFaces)
        XCTAssertEqual(field.accessibilityValue, "Hi Alice and A quote ok")
        let atoms = editor.accessibilityElements?.compactMap { $0 as? AtomElement } ?? []
        XCTAssertEqual(atoms.map(\.atom.kind), ["citation"], "role=none emits no UIAccessibilityElement")
        XCTAssertTrue(field.pressAtom(mentionRange))
        XCTAssertEqual(field.selectedRange, mentionRange, "press still selects role=none atom")

        XCTAssertEqual(reader.readerAtomRuns().map(\.label), ["A quote"])
        XCTAssertTrue(reader.hasReaderAtoms)
        let passiveFrame = try XCTUnwrap(reader.readerAtomFrame(mentionRange.location, NSMaxRange(mentionRange)))
        XCTAssertGreaterThan(passiveFrame.width, 0)
        XCTAssertNil(reader.inlineLinkTarget(at: CGPoint(x: passiveFrame.midX, y: passiveFrame.midY)))
    }

    func testPassiveOnlyFieldAndReaderStaySingleAccessibilityElementsOnIOS() throws {
        let (_, editor, field, reader) = mount(passiveText, kinds: passiveKinds, faces: passiveFaces)
        XCTAssertEqual(field.accessibilityValue, "Hi Alice ok")
        XCTAssertNil(editor.accessibilityElements, "no extra elements beside text view when all atoms are role=none")
        XCTAssertNotNil(field.atomTap, "tap recognizer still installed so tapping selects the atom")
        XCTAssertTrue(field.pressAtom(mentionRange))
        XCTAssertEqual(field.selectedRange, mentionRange)

        XCTAssertFalse(reader.hasReaderAtoms)
        XCTAssertTrue(reader.readerAtomElements().isEmpty)
        XCTAssertTrue(reader.isAccessibilityElement, "reader stays reachable as one static text element")
        XCTAssertEqual(reader.accessibilityLabel, "Hi Alice ok")
    }
}
#endif
