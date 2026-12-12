import XCTest
@testable import ExactKit
@testable import ExactControls
@testable import ExactNavigation
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// A `visibility: visible` inline span inside a hidden paragraph stays in the
/// accessibility tree, and only that span is spoken. The paragraph's source
/// text is unchanged. A fully hidden paragraph stays out of the tree. A link
/// `visibility` or `aria-hidden` takes out is no element of its own.
final class HiddenInlineAccessibilityIOSTests: XCTestCase {
    #if os(macOS)
    private var window: NSWindow?
    override func tearDown() { window?.close(); window = nil; super.tearDown() }
    #else
    private var window: UIWindow?
    override func tearDown() { window?.isHidden = true; window = nil; super.tearDown() }
    #endif

    /// `op` first, as the host writes a paragraph, so each run's `visibility` is the streaming decoder's.
    private func wire(_ json: String) -> Batch {
        let batch = Batch.decode(Data(json.utf8))
        precondition(batch.error == nil, batch.error ?? json)
        return batch
    }

    private func presenter() -> Presenter {
        let p = Presenter()
        #if os(macOS)
        _ = NSApplication.shared
        p.viewport.frame = NSRect(x: 0, y: 0, width: 400, height: 200)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        self.window = window
        #else
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 200))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        self.window = window
        #endif
        return p
    }

    private func label(_ node: NodeView) -> String? {
        #if os(macOS)
        node.accessibilityLabel()
        #else
        node.accessibilityLabel
        #endif
    }

    private func exposed(_ node: NodeView) -> Bool {
        #if os(macOS)
        node.isAccessibilityElement()
        #else
        node.isAccessibilityElement
        #endif
    }

    func testAParagraphSpeaksItsLabelAndValueWithoutTheHiddenRun() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text"],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Glyph", "accessibilityElementsHidden": "true"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "Gone"], "style": ["display": "none"]],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Invisible"], "style": ["visibility": "hidden"]],
            ["op": "children", "id": 2, "ids": [1, 3, 4, 5]],
            ["op": "roots", "ids": [2]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 40],
            paragraphWithHiddenRun(1, before: "Total ", hidden: "(approx.)", after: "12"),
        ]))
        let node = try XCTUnwrap(p.views[1])
        let parent = try XCTUnwrap(p.views[2])
        XCTAssertEqual(parent.drawnContent, "Total (approx.)12 Invisible")
        XCTAssertEqual(parent.spokenContent, "Total 12 Invisible")
        XCTAssertEqual(parent.exposedContent(naming: false), "Total 12")
        XCTAssertEqual(label(node), "Total 12")
        XCTAssertEqual(node.paragraphText, "Total (approx.)12")
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["accessibilityLabel": "Balance"]]]))
        XCTAssertEqual(label(node), "Balance")
        #if os(macOS)
        XCTAssertEqual(node.accessibilityValue() as? String, "Total 12")
        #else
        XCTAssertEqual(node.accessibilityValue, "Total 12")
        #endif
    }

    func testALinkAndItsParagraphOmitAnAriaHiddenRunsDescendants() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "style": ["font_size": 18]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 40],
        ]))
        p.apply(wire(#"{"ops":[{"op":"paragraph","id":1,"runs":[{"id":2,"parent":1,"paint":false,"props":{"href":"/total"},"style":{"font_size":18}},{"id":3,"parent":2,"paint":true,"props":{"text":"Total "},"style":{"font_size":18}},{"id":4,"parent":2,"paint":false,"props":{"accessibilityElementsHidden":"true"}},{"id":5,"parent":4,"paint":true,"props":{"text":"(approx.)"},"style":{"font_size":18}},{"id":6,"parent":2,"paint":true,"props":{"text":"12"},"style":{"font_size":18}},{"id":7,"parent":2,"paint":true,"props":{"text":"￼","inlineBox":"12 12 0 0","accessibilityLabel":" in cash"}}]}]}"#))
        let elements = try XCTUnwrap(p.axElements(roots: [p.viewport])["elements"] as? [[String: Any]])
        XCTAssertEqual(elements.first { $0["id"] as? UInt32 == 2 }?["name"] as? String, "Total 12")
        XCTAssertEqual(elements.first { $0["id"] as? UInt32 == 1 }?["name"] as? String, "Total 12 in cash")
    }

    func testLabelledByReadsVisibleTargetsAndIncludesAllWordsOfHiddenTargets() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "props": ["id": "sum"]],
            ["op": "create", "id": 2, "kind": "button", "props": ["accessibilityLabelledBy": "sum"]],
            ["op": "create", "id": 3, "kind": "button", "props": ["accessibilityLabelledBy": "amount", "accessibilityDescribedBy": "sum"]],
            ["op": "roots", "ids": [1, 2, 3]],
        ]))
        p.apply(wire(#"{"ops":[{"op":"paragraph","id":1,"runs":[{"id":11,"parent":1,"paint":true,"props":{"text":"Total "}},{"id":12,"parent":1,"paint":false,"props":{"id":"amount"}},{"id":13,"parent":12,"paint":true,"props":{"text":"(approx.)","accessibilityElementsHidden":"true"}},{"id":14,"parent":12,"paint":true,"props":{"text":"12"}},{"id":15,"parent":12,"paint":true,"props":{"text":"￼","inlineBox":"12 12 0 0","inlineBoxHidden":"true","accessibilityLabel":" in cash"}},{"id":16,"parent":1,"paint":true,"props":{"text":" today"},"style":{"visibility":"hidden"}}]}]}"#))
        let whole = try XCTUnwrap(p.views[2])
        let run = try XCTUnwrap(p.views[3])
        XCTAssertEqual(whole.authoredLabel, "Total 12")
        XCTAssertEqual(run.authoredLabel, "12")
        XCTAssertEqual(run.accessibleDescription, "Total 12")
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["accessibilityElementsHidden": "true"]]]))
        XCTAssertEqual(whole.authoredLabel, "Total (approx.)12 in cash today")
        XCTAssertEqual(run.authoredLabel, "(approx.)12 in cash")

        p.apply(wire(#"{"ops":[{"op":"props","id":1,"clear":["accessibilityElementsHidden"]},{"op":"style","id":1,"style":{"visibility":"hidden"}},{"op":"paragraph","id":1,"runs":[{"id":11,"parent":1,"paint":true,"props":{"text":"Tax included"},"style":{"visibility":"hidden"}}]}]}"#))
        XCTAssertEqual(whole.authoredLabel, "Tax included")
    }

    func testLiveRegionTracksTheSpokenWords() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "props": ["accessibilityRole": "status"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 40],
            paragraphWithHiddenRun(1, before: "Total ", hidden: "(approx.)", after: "12"),
        ]))
        let status = try XCTUnwrap(p.views[1])
        XCTAssertEqual(status.liveText, "Total 12")
        #if !os(macOS)
        var announcements: [String] = []
        let post = Presenter.postAnnouncement
        Presenter.postAnnouncement = { announcements.append($0.string) }
        defer { Presenter.postAnnouncement = post }
        #endif
        p.apply(wireBatch([paragraphWithHiddenRun(1, before: "Total ", hidden: "(approx.)", after: "13")]))
        XCTAssertEqual(status.liveText, "Total 13")
        #if os(macOS)
        let children = try XCTUnwrap(status.textAccessibilityChildren() as? [NSAccessibilityElement])
        XCTAssertEqual(children.map { $0.accessibilityLabel() }, ["Total 13"])
        #else
        XCTAssertEqual(announcements, ["Total 13"])
        #endif
    }

    func testATabFaceKeepsTheHiddenRunInItsTitle() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "button", "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 2, "kind": "text"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            paragraphWithHiddenRun(2, before: "Inbox", hidden: " (new)", after: ""),
        ]))
        XCTAssertEqual(TabFace(try XCTUnwrap(p.views[1])).title, "Inbox (new)")
    }

    func testAVisibleInlineSpanOfAHiddenParagraphStaysExposed() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "style": ["font_size": 18]],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "Gone"], "style": ["font_size": 18, "visibility": "hidden"]],
            ["op": "roots", "ids": [1, 4]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 40.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 50.0, "w": 300.0, "h": 40.0],
        ]))
        p.apply(wire(#"{"ops":[{"op":"paragraph","id":1,"runs":[{"id":2,"parent":1,"paint":true,"props":{"text":"Secret"},"style":{"font_size":18,"visibility":"hidden"}},{"id":3,"parent":1,"paint":true,"props":{"text":"Shown"},"style":{"font_size":18,"visibility":"visible"}}]}]}"#))
        let node = try XCTUnwrap(p.views[1])
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["font_size": 18, "visibility": "hidden"]]]))
        XCTAssertTrue(node.accessibilityVisible, "the visible run stays in the tree")
        XCTAssertTrue(exposed(node))
        XCTAssertEqual(label(node), "Shown")
        XCTAssertFalse(node.spokenContent.contains("Secret"))
        XCTAssertTrue(node.paragraphText.contains("Secret"), "selection still reads the source")
        let gone = try XCTUnwrap(p.views[4])
        XCTAssertFalse(gone.accessibilityVisible, "a fully hidden paragraph stays out")
        XCTAssertFalse(exposed(gone))
    }

    func testHiddenInteractiveRunsAreNotAccessibilityChildren() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "style": ["font_size": 18, "visibility": "hidden"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 40.0],
        ]))
        let quiet = #"{"id":4,"parent":1,"paint":true,"props":{"text":"Quiet","href":"/quiet","accessibilityElementsHidden":"true"},"style":{"font_size":18,"visibility":"visible"}}"#
        p.apply(wire(#"{"ops":[{"op":"paragraph","id":1,"runs":[{"id":2,"parent":1,"paint":true,"props":{"text":"Secret","href":"/secret"},"style":{"font_size":18,"visibility":"hidden"}},{"id":3,"parent":1,"paint":true,"props":{"text":"Shown","href":"/shown"},"style":{"font_size":18,"visibility":"visible"}},"# + quiet
            + #",{"id":5,"parent":1,"paint":false,"props":{"accessibilityElementsHidden":"true"},"style":{"font_size":18,"visibility":"visible"}},{"id":6,"parent":5,"paint":true,"props":{"text":"Inside","href":"/inside"},"style":{"font_size":18,"visibility":"visible"}}]}]}"#))
        let node = try XCTUnwrap(p.views[1])
        let links = (node.textAccessibilityChildren() ?? []).compactMap { ($0 as? InspectionOwned)?.inspectionViewId }.filter { $0 != node.id }
        XCTAssertEqual(links, [3], "not the link `visibility` hides, nor the two `aria-hidden` takes out")
        p.apply(wire(#"{"ops":[{"op":"paragraph","id":1,"runs":["# + quiet + "]}]}"))
        XCTAssertNil(node.textAccessibilityChildren())
        XCTAssertFalse(exposed(node), "with every visible run aria-hidden, the paragraph is not a stop")
        let plain = #"{"id":7,"parent":1,"paint":true,"props":{"text":"Plain "},"style":{"font_size":18,"visibility":"visible"}}"#
        p.apply(wire(#"{"ops":[{"op":"paragraph","id":1,"runs":["# + plain + "," + quiet + "]}]}"))
        XCTAssertNil(node.textAccessibilityChildren())
        XCTAssertTrue(exposed(node), "its one link out, the paragraph with spoken words is the element")
        XCTAssertEqual(label(node), "Plain ")
    }

    func testAVisibleLinkOmitsHiddenTextInsideItsRange() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "style": ["font_size": 18]],
            ["op": "roots", "ids": [1]], ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 40]
        ]))
        p.apply(wire(#"{"ops":[{"op":"paragraph","id":1,"runs":[{"id":2,"parent":1,"paint":false,"props":{"href":"/link"},"style":{"font_size":18}},{"id":3,"parent":2,"paint":true,"props":{"text":"Shown"},"style":{"font_size":18}},{"id":4,"parent":2,"paint":true,"props":{"text":"Secret"},"style":{"font_size":18,"visibility":"hidden"}}]}]}"#))
        let labels = (p.axElements(roots: [p.viewport])["elements"] as? [[String: Any]] ?? []).compactMap { $0["name"] as? String }
        XCTAssertTrue(labels.contains("Shown"))
        XCTAssertFalse(labels.contains { $0.contains("Secret") })
    }

    func testInlineLinkARIAUnavailabilityAndAncestorState() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["accessibilityRole": "group", "accessibilityDisabled": "true"]],
            ["op": "create", "id": 2, "kind": "text", "style": ["font_size": 18]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 40.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 40.0],
        ]))
        func paragraph(_ disabled: String?) {
            let state = disabled.map { ",\"accessibilityDisabled\":\"\($0)\"" } ?? ""
            p.apply(wire(#"{"ops":[{"op":"paragraph","id":2,"runs":[{"id":3,"parent":2,"paint":true,"props":{"text":"Updates","href":"/updates""# + state + #"},"style":{"font_size":18}}]}]}"#))
        }
        func unavailable() throws -> Bool {
            let node = try XCTUnwrap(p.views[2])
            let link = try XCTUnwrap((node.textAccessibilityChildren() ?? []).first { ($0 as? InspectionOwned)?.inspectionViewId == 3 })
            #if os(macOS)
            return (link as? NSAccessibilityElement)?.accessibilityAttributeValue(.enabled) as? Bool == false
            #else
            return (link as? UIAccessibilityElement)?.accessibilityTraits.contains(.notEnabled) == true
            #endif
        }
        paragraph(nil)
        XCTAssertTrue(try unavailable(), "a disabled ancestor reaches the inline link")
        paragraph("false")
        XCTAssertFalse(try unavailable(), "the run's explicit false overrides its ancestor")
        paragraph("true")
        XCTAssertTrue(try unavailable(), "the run's own state reaches its exposed element")
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["accessibilityDisabled": "false"]]]))
        XCTAssertTrue(try unavailable(), "the run's own true survives clearing the ancestor")
        paragraph(nil)
        XCTAssertFalse(try unavailable(), "clearing the run and ancestor restores the link")
    }

    func testParagraphWithEveryWordAriaHiddenIsNotAnAccessibilityStop() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "style": ["font_size": 16]],
            ["op": "create", "id": 2, "kind": "text", "props": ["accessibilityRole": "status"], "style": ["font_size": 16]],
            ["op": "roots", "ids": [1, 2]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 30.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 40.0, "w": 200.0, "h": 30.0],
            paragraphWithHiddenRun(1, before: "", hidden: "Decorative", after: ""),
            paragraphWithHiddenRun(2, before: "", hidden: "Quiet status", after: ""),
        ]))
        let node = try XCTUnwrap(p.views[1])
        let status = try XCTUnwrap(p.views[2])
        XCTAssertEqual(node.drawnContent, "Decorative")
        XCTAssertEqual(node.spokenContent, "")
        XCTAssertFalse(exposed(node), "a paragraph whose every word is aria-hidden is not an accessibility stop")
        #if os(macOS)
        XCTAssertFalse(exposed(status), "a status paragraph whose every word is aria-hidden is not a stop")
        #endif

        // Giving an authored aria-label exposes the paragraph with that label.
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["accessibilityLabel": "Ornament"]]]))
        XCTAssertTrue(exposed(node))
        XCTAssertEqual(label(node), "Ornament")
        p.apply(wireBatch([["op": "props", "id": 1, "clear": ["accessibilityLabel"]]]))
        XCTAssertFalse(exposed(node))

        // Restoring a spoken run re-exposes the paragraph with its spoken words.
        p.apply(wireBatch([paragraphWithHiddenRun(1, before: "Visible ", hidden: "Decorative", after: "")]))
        XCTAssertTrue(exposed(node))
        XCTAssertEqual(label(node), "Visible ")
    }

    func testNativeButtonFaceSeparatesDrawnTitleAndSpokenLabel() throws {
        let p = presenter()
        let faces: [UInt32: ButtonFace] = [
            1: ButtonFace(json: Data(#"{"button":true,"title":"Save (⌘S)","spokenTitle":"Save","fits":true}"#.utf8)),
            2: ButtonFace(json: Data(#"{"button":true,"title":"Decorative","spokenTitle":"","fits":true}"#.utf8)),
            3: ButtonFace(json: Data(#"{"button":true,"title":"Save (⌘S)","spokenTitle":"Save","fits":true}"#.utf8)),
        ]
        p.buttonFace = { faces[$0] ?? ButtonFace() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "control", "props": ["type": "button"]],
            ["op": "create", "id": 2, "kind": "control", "props": ["type": "button"]],
            ["op": "create", "id": 3, "kind": "control", "props": ["type": "button", "accessibilityLabel": "Commit"]],
            ["op": "roots", "ids": [1, 2, 3]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 120.0, "h": 32.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 40.0, "w": 120.0, "h": 32.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 80.0, "w": 120.0, "h": 32.0],
        ]))
        let partial = try XCTUnwrap(p.views[1])
        let hiddenAll = try XCTUnwrap(p.views[2])
        let labelled = try XCTUnwrap(p.views[3])
        XCTAssertEqual(partial.drawnContent, "Save (⌘S)")
        XCTAssertEqual(partial.spokenContent, "Save")
        XCTAssertEqual(partial.accessibleName, "Save")
        XCTAssertEqual(hiddenAll.drawnContent, "Decorative")
        XCTAssertEqual(hiddenAll.spokenContent, "")
        XCTAssertEqual(hiddenAll.accessibleName, "")
        XCTAssertEqual(labelled.accessibleName, "Commit")
        #if os(macOS)
        let b1 = try XCTUnwrap(p.controls.controls[1] as? NativeButtonMac)
        let b2 = try XCTUnwrap(p.controls.controls[2] as? NativeButtonMac)
        let b3 = try XCTUnwrap(p.controls.controls[3] as? NativeButtonMac)
        XCTAssertEqual(b1.title, "Save (⌘S)")
        XCTAssertEqual(b1.accessibilityLabel(), "Save")
        XCTAssertEqual(b1.cell?.accessibilityAttributeValue(.title) as? String, "Save")
        XCTAssertEqual(b2.title, "Decorative")
        XCTAssertEqual(b2.accessibilityLabel(), "")
        XCTAssertEqual(b2.cell?.accessibilityAttributeValue(.title) as? String, "")
        XCTAssertEqual(b3.title, "Save (⌘S)")
        XCTAssertEqual(b3.accessibilityLabel(), "Commit")
        #else
        let b1 = try XCTUnwrap(p.controls.controls[1] as? NativeButtonIOS)
        let b2 = try XCTUnwrap(p.controls.controls[2] as? NativeButtonIOS)
        let b3 = try XCTUnwrap(p.controls.controls[3] as? NativeButtonIOS)
        XCTAssertEqual(b1.configuration?.title, "Save (⌘S)")
        XCTAssertEqual(b1.accessibilityLabel, "Save")
        XCTAssertEqual(b2.configuration?.title, "Decorative")
        XCTAssertEqual(b2.accessibilityLabel, "")
        XCTAssertEqual(b3.configuration?.title, "Save (⌘S)")
        XCTAssertEqual(b3.accessibilityLabel, "Commit")
        #endif
    }

    func testTabFaceSeparatesDrawnAndSpokenTitleAndBadge() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "button", "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 2, "kind": "text"],
            ["op": "create", "id": 3, "kind": "view", "style": ["background_color": [255.0, 59.0, 48.0, 255.0]]],
            ["op": "create", "id": 4, "kind": "text"],
            ["op": "create", "id": 5, "kind": "button", "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 6, "kind": "text"],
            ["op": "create", "id": 7, "kind": "view", "style": ["background_color": [255.0, 59.0, 48.0, 255.0]]],
            ["op": "create", "id": 8, "kind": "text"],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "children", "id": 7, "ids": [8]],
            ["op": "children", "id": 5, "ids": [6, 7]],
            ["op": "roots", "ids": [1, 5]],
            paragraphWithHiddenRun(2, before: "Inbox", hidden: " (new)", after: ""),
            paragraphWithHiddenRun(4, before: "3", hidden: " unread", after: ""),
            paragraphWithHiddenRun(6, before: "", hidden: "Decor", after: ""),
            paragraphWithHiddenRun(8, before: "", hidden: "!", after: ""),
        ]))
        let inbox = TabFace(try XCTUnwrap(p.views[1]))
        XCTAssertEqual(inbox.title, "Inbox (new)")
        XCTAssertEqual(inbox.spokenTitle, "Inbox")
        XCTAssertEqual(inbox.accessibilityLabel, "Inbox")
        XCTAssertEqual(inbox.badge, "3 unread")
        XCTAssertEqual(inbox.spokenBadge, "3")

        let hidden = TabFace(try XCTUnwrap(p.views[5]))
        XCTAssertEqual(hidden.title, "Decor")
        XCTAssertEqual(hidden.spokenTitle, "")
        XCTAssertEqual(hidden.accessibilityLabel, "")
        XCTAssertEqual(hidden.badge, "!")
        XCTAssertNil(hidden.spokenBadge)
    }

    #if os(macOS)
    func testMacToolbarItemsGroupReadoutAndWindowTitleSpeakWithoutAriaHiddenRuns() throws {
        let p = presenter()
        let win = try XCTUnwrap(window)
        win.setContentSize(NSSize(width: 900, height: 240))
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "inbox"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "inbox"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 4, "kind": "text", "props": ["accessibilityRole": "heading", "accessibilityHeadingLevel": "1"]],
            ["op": "create", "id": 5, "kind": "text"],
            ["op": "create", "id": 6, "kind": "view", "props": ["accessibilityRole": "tablist", "accessibilityLabel": "View"]],
            ["op": "create", "id": 7, "kind": "button", "props": ["accessibilityRole": "tab", "accessibilitySelected": "true"], "handlers": ["press"]],
            ["op": "create", "id": 8, "kind": "text"],
            ["op": "create", "id": 9, "kind": "button", "props": ["accessibilityRole": "tab"], "handlers": ["press"]],
            ["op": "create", "id": 10, "kind": "text"],
            ["op": "create", "id": 11, "kind": "button", "props": ["testId": "std-btn"], "handlers": ["press"]],
            ["op": "create", "id": 12, "kind": "text"],
            ["op": "create", "id": 13, "kind": "button", "props": ["testId": "hidden-btn"], "handlers": ["press"]],
            ["op": "create", "id": 14, "kind": "text"],
            ["op": "create", "id": 15, "kind": "button", "props": ["testId": "ink-btn"], "style": ["text_color": [0.0, 122.0, 255.0, 255.0], "written": ["text_color"]], "handlers": ["press"]],
            ["op": "create", "id": 16, "kind": "text"],
            ["op": "create", "id": 17, "kind": "button", "props": ["testId": "ink-hidden"], "style": ["text_color": [0.0, 122.0, 255.0, 255.0], "written": ["text_color"]], "handlers": ["press"]],
            ["op": "create", "id": 18, "kind": "text"],
            ["op": "create", "id": 19, "kind": "text", "props": ["accessibilityRole": "status", "testId": "hidden-readout"]],
            ["op": "children", "id": 7, "ids": [8]],
            ["op": "children", "id": 9, "ids": [10]],
            ["op": "children", "id": 6, "ids": [7, 9]],
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 13, "ids": [14]],
            ["op": "children", "id": 15, "ids": [16]],
            ["op": "children", "id": 17, "ids": [18]],
            ["op": "children", "id": 3, "ids": [4, 5, 6, 11, 13, 15, 17, 19]],
            ["op": "children", "id": 2, "ids": [3, 20]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 640.0, "h": 240.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 640.0, "h": 240.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 640.0, "h": 44.0],
            ["op": "frame", "id": 20, "x": 0.0, "y": 44.0, "w": 640.0, "h": 196.0],
            ["op": "frame", "id": 19, "x": 0.0, "y": 0.0, "w": 80.0, "h": 24.0],
            paragraphWithHiddenRun(4, before: "Inbox", hidden: " (3)", after: ""),
            paragraphWithHiddenRun(5, before: "Updated", hidden: " •", after: ""),
            paragraphWithHiddenRun(8, before: "All", hidden: " (9)", after: ""),
            paragraphWithHiddenRun(10, before: "Unread", hidden: "", after: ""),
            paragraphWithHiddenRun(12, before: "Save", hidden: " (⌘S)", after: ""),
            paragraphWithHiddenRun(14, before: "", hidden: "Hidden", after: ""),
            paragraphWithHiddenRun(16, before: "Send", hidden: " (↵)", after: ""),
            paragraphWithHiddenRun(18, before: "", hidden: "Quiet", after: ""),
            paragraphWithHiddenRun(19, before: "", hidden: "Synced", after: ""),
        ]))
        p.toolbar.attach(to: win)
        defer { p.toolbar.detach() }
        win.layoutIfNeeded()
        p.toolbar.syncAccessibility()

        XCTAssertEqual(win.title, "Inbox (3)")
        XCTAssertEqual(win.accessibilityTitle(), "Inbox")
        XCTAssertEqual(win.subtitle, "Updated •")
        if let titleEl = win.accessibilityTitleUIElement() as? NSAccessibilityProtocol {
            XCTAssertEqual(titleEl.accessibilityLabel(), "Inbox")
        }

        let stdItem = try XCTUnwrap(p.toolbar.items[11])
        XCTAssertEqual(stdItem.title, "Save (⌘S)")
        XCTAssertEqual(stdItem.label, "Save")
        let hiddenItem = try XCTUnwrap(p.toolbar.items[13])
        XCTAssertEqual(hiddenItem.title, "Hidden")
        XCTAssertEqual(hiddenItem.label, "")

        let inkBtn = try XCTUnwrap(p.toolbar.items[15]?.view as? NSButton)
        XCTAssertEqual(inkBtn.title, "Send (↵)")
        XCTAssertEqual(inkBtn.accessibilityLabel(), "Send")
        XCTAssertEqual(inkBtn.cell?.accessibilityAttributeValue(.title) as? String, "Send")

        let inkHidden = try XCTUnwrap(p.toolbar.items[17]?.view as? NSButton)
        XCTAssertEqual(inkHidden.title, "Quiet")
        XCTAssertEqual(inkHidden.accessibilityLabel(), "")
        XCTAssertEqual(inkHidden.cell?.accessibilityAttributeValue(.title) as? String, "")

        let readoutView = try XCTUnwrap(p.toolbar.items[19]?.view)
        XCTAssertFalse(readoutView.isAccessibilityElement(), "an all-aria-hidden toolbar readout is not a stop")
        XCTAssertTrue(readoutView.isAccessibilityHidden())

        let axByID = Dictionary(p.toolbar.accessibilityItems.map { ($0.id, $0.object) }, uniquingKeysWith: { a, _ in a })
        let stdFacts = try XCTUnwrap(axByID[11].flatMap(Presenter.axFacts))
        XCTAssertEqual(stdFacts.label, "Save")
        let hiddenFacts = try XCTUnwrap(axByID[13].flatMap(Presenter.axFacts))
        XCTAssertEqual(hiddenFacts.label, "")
        let segFacts = try XCTUnwrap(axByID[7].flatMap(Presenter.axFacts))
        XCTAssertEqual(segFacts.label, "All")
        XCTAssertEqual(p.toolbar.segments.item?.subitems.first?.title, "All (9)")
        XCTAssertEqual(p.toolbar.segments.item?.subitems.first?.label, "All")
    }

    func testMacTableColumnSidebarStatusItemAndSheetSpeakWithoutAriaHiddenRuns() throws {
        // Table column headers via compiled Contract table plan (real `DataTableMac` projection)
        do {
            let plan = try TableFixture.plan("""
            component App
              view
                table testId="ledger"
                  thead
                    tr
                      th
                        text
                          text "Price"
                          text aria-hidden="true" " (USD)"
                      th
                        text
                          text aria-hidden="true" "HiddenCol"
                  tbody
                    tr
                      td
                        text "10"
                      td
                        text "A"
            """)
            _ = NSApplication.shared
            let session = ExactApp.shared.makeSession(label: "hidden-col-table")
            let size = CGSize(width: 400, height: 200)
            let tableWin = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
            tableWin.isReleasedWhenClosed = false
            defer { session.destroy(); tableWin.close() }
            tableWin.contentView = ExactView(session: session)
            tableWin.layoutIfNeeded()
            XCTAssertNil(session.boot(plan: plan, size: size).error)
            session.presenter.settlePump()
            func findTable(in view: NSView) -> NSTableView? {
                if let found = view as? NSTableView { return found }
                return view.subviews.lazy.compactMap { findTable(in: $0) }.first
            }
            let tableView = try XCTUnwrap(findTable(in: session.presenter.viewport))
            let column = try XCTUnwrap(tableView.tableColumns.first)
            XCTAssertEqual(column.title, "Price (USD)")
            XCTAssertEqual(column.headerCell.accessibilityLabel(), "Price")
            XCTAssertEqual(column.headerCell.accessibilityTitle(), "Price")
            let hiddenCol = try XCTUnwrap(tableView.tableColumns.last)
            XCTAssertEqual(hiddenCol.title, "HiddenCol")
            XCTAssertEqual(hiddenCol.headerCell.accessibilityLabel(), "")
            XCTAssertEqual(hiddenCol.headerCell.accessibilityTitle(), "")
        }

        let p = presenter()
        defer { p.statusItems.reset() }
        p.apply(wireBatch([
            // Sidebar tab + badge
            ["op": "create", "id": 20, "kind": "button", "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 21, "kind": "text"],
            ["op": "create", "id": 22, "kind": "view", "style": ["background_color": [255.0, 59.0, 48.0, 255.0]]],
            ["op": "create", "id": 23, "kind": "text"],
            ["op": "create", "id": 24, "kind": "button", "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 25, "kind": "text"],
            ["op": "create", "id": 26, "kind": "view", "style": ["background_color": [255.0, 59.0, 48.0, 255.0]]],
            ["op": "create", "id": 27, "kind": "text"],
            // Status item
            ["op": "create", "id": 30, "kind": "button", "props": ["menuPlacement": "status", "testId": "mail-status"], "handlers": ["press"]],
            ["op": "create", "id": 31, "kind": "text"],
            // Sheet title heading + all-hidden heading
            ["op": "create", "id": 40, "kind": "text", "props": ["accessibilityRole": "heading"]],
            ["op": "create", "id": 41, "kind": "text", "props": ["accessibilityRole": "heading"]],
            ["op": "children", "id": 22, "ids": [23]],
            ["op": "children", "id": 20, "ids": [21, 22]],
            ["op": "children", "id": 26, "ids": [27]],
            ["op": "children", "id": 24, "ids": [25, 26]],
            ["op": "children", "id": 30, "ids": [31]],
            ["op": "roots", "ids": [20, 24, 30, 40, 41]],
            paragraphWithHiddenRun(21, before: "Inbox", hidden: " (new)", after: ""),
            paragraphWithHiddenRun(23, before: "3", hidden: " unread", after: ""),
            paragraphWithHiddenRun(25, before: "", hidden: "Decor", after: ""),
            paragraphWithHiddenRun(27, before: "", hidden: "!", after: ""),
            paragraphWithHiddenRun(31, before: "Mail", hidden: " (3)", after: ""),
            paragraphWithHiddenRun(40, before: "Details", hidden: " #42", after: ""),
            paragraphWithHiddenRun(41, before: "", hidden: "Quiet", after: ""),
        ]))

        // Sidebar row title & badge
        let cell1 = SidebarCell(SidebarRow(tab: 20, face: TabFace(try XCTUnwrap(p.views[20])), testId: nil))
        XCTAssertEqual(cell1.textField?.stringValue, "Inbox (new)")
        XCTAssertEqual(cell1.textField?.accessibilityLabel(), "Inbox")
        XCTAssertEqual(cell1.textField?.accessibilityValue() as? String, "Inbox")
        let badge1 = try XCTUnwrap(cell1.subviews.compactMap { $0 as? NSButton }.first)
        XCTAssertEqual(badge1.title, "3 unread")
        XCTAssertEqual(badge1.accessibilityLabel(), "3")
        XCTAssertEqual(badge1.cell?.accessibilityAttributeValue(.title) as? String, "3")

        let cell2 = SidebarCell(SidebarRow(tab: 24, face: TabFace(try XCTUnwrap(p.views[24])), testId: nil))
        XCTAssertEqual(cell2.textField?.isAccessibilityElement(), false)
        let badge2 = try XCTUnwrap(cell2.subviews.compactMap { $0 as? NSButton }.first)
        XCTAssertFalse(badge2.isAccessibilityElement())
        XCTAssertTrue(badge2.isAccessibilityHidden())

        // Status item
        p.statusItems.sync()
        let statusBtn = try XCTUnwrap(p.statusItems.items[30]?.button)
        XCTAssertEqual(statusBtn.title, "Mail (3)")
        XCTAssertEqual(statusBtn.accessibilityLabel(), "Mail")
        XCTAssertEqual(statusBtn.accessibilityTitle(), "Mail")

        // Route sheet title
        let chromeTitle = RouteChromeTitle(labelWithString: "Details #42")
        chromeTitle.heading = p.views[40]
        XCTAssertEqual(chromeTitle.stringValue, "Details #42")
        XCTAssertEqual(chromeTitle.accessibilityLabel(), "Details")
        XCTAssertEqual(chromeTitle.accessibilityValue() as? String, "Details")
        XCTAssertTrue(chromeTitle.isAccessibilityElement())
        chromeTitle.heading = p.views[41]
        XCTAssertFalse(chromeTitle.isAccessibilityElement())
    }
    #else
    func testIOSBarButtonsNavigationTitleAndMenuOverlaySpeakWithoutAriaHiddenRuns() throws {
        let p = presenter()
        let faces: [UInt32: ButtonFace] = [
            12: ButtonFace(json: Data(#"{"button":true,"title":"Edit (draft)","spokenTitle":"Edit","fits":true}"#.utf8)),
            13: ButtonFace(json: Data(#"{"button":true,"title":"Decor","spokenTitle":"","fits":true}"#.utf8)),
        ]
        p.buttonFace = { faces[$0] ?? ButtonFace() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 2, "kind": "text", "props": ["accessibilityRole": "heading", "accessibilityHeadingLevel": "2"]],
            ["op": "create", "id": 3, "kind": "text"],
            ["op": "create", "id": 10, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 11, "kind": "text"],
            ["op": "create", "id": 12, "kind": "control", "props": ["type": "button"], "handlers": ["press"]],
            ["op": "create", "id": 13, "kind": "control", "props": ["type": "button"], "handlers": ["press"]],
            ["op": "create", "id": 14, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 15, "kind": "text"],
            // Menu invoker + menu popover
            ["op": "create", "id": 20, "kind": "button", "props": ["popovertarget": "actions"]],
            ["op": "create", "id": 21, "kind": "text"],
            ["op": "create", "id": 22, "kind": "view", "props": ["id": "actions", "popover": "auto", "accessibilityRole": "menu"]],
            ["op": "create", "id": 23, "kind": "button", "props": ["accessibilityRole": "menuitem"], "handlers": ["press"]],
            ["op": "create", "id": 24, "kind": "text", "props": ["text": "Delete"]],
            // All-aria-hidden header title
            ["op": "create", "id": 30, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 31, "kind": "text", "props": ["accessibilityRole": "heading", "accessibilityHeadingLevel": "2"]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 14, "ids": [15]],
            ["op": "children", "id": 1, "ids": [2, 3, 10, 12, 13, 14]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 23, "ids": [24]],
            ["op": "children", "id": 22, "ids": [23]],
            ["op": "children", "id": 30, "ids": [31]],
            ["op": "roots", "ids": [1, 20, 22, 30]],
            ["op": "frame", "id": 20, "x": 0.0, "y": 0.0, "w": 120.0, "h": 40.0],
            paragraphWithHiddenRun(2, before: "Inbox", hidden: " (3)", after: ""),
            paragraphWithHiddenRun(3, before: "Updated", hidden: " •", after: ""),
            paragraphWithHiddenRun(11, before: "Share", hidden: " (beta)", after: ""),
            paragraphWithHiddenRun(15, before: "", hidden: "Hidden", after: ""),
            paragraphWithHiddenRun(21, before: "More", hidden: " (…)", after: ""),
            paragraphWithHiddenRun(31, before: "", hidden: "Quiet", after: ""),
        ]))

        // Bar button items (custom + native, partial + all-aria-hidden)
        let customPartial = HeaderShape.Item(try XCTUnwrap(p.views[10]))
        XCTAssertEqual(customPartial.title, "Share (beta)")
        XCTAssertEqual(customPartial.label, "Share")
        let nativePartial = HeaderShape.Item(try XCTUnwrap(p.views[12]))
        XCTAssertEqual(nativePartial.title, "Edit (draft)")
        XCTAssertEqual(nativePartial.label, "Edit")
        let nativeAllHidden = HeaderShape.Item(try XCTUnwrap(p.views[13]))
        XCTAssertEqual(nativeAllHidden.title, "Decor")
        XCTAssertEqual(nativeAllHidden.label, "")
        let customAllHidden = HeaderShape.Item(try XCTUnwrap(p.views[14]))
        XCTAssertEqual(customAllHidden.title, "Hidden")
        XCTAssertEqual(customAllHidden.label, "")

        // Navigation title + subtitle with aria-hidden runs -> drawn HeaderTitleView with spoken accessibility
        let titleGroup = try XCTUnwrap(HeaderTitle(header: try XCTUnwrap(p.views[1]), heading: try XCTUnwrap(p.views[2]), tap: nil, apart: []))
        XCTAssertTrue(titleGroup.hasSpokenDifference)
        XCTAssertTrue(titleGroup.drawn)
        XCTAssertEqual(titleGroup.titleLabel, "Inbox")
        XCTAssertEqual(titleGroup.subtitle, "Updated •")
        XCTAssertEqual(titleGroup.spoken, "Updated")
        let titleView = HeaderTitleView(host: p.navigationHost)
        titleView.update(titleGroup, title: "Inbox (3)")
        XCTAssertEqual(titleView.title.text, "Inbox (3)")
        XCTAssertEqual(titleView.accessibilityLabel, "Inbox")
        XCTAssertEqual(titleView.accessibilityValue, "Updated")
        XCTAssertTrue(titleView.isAccessibilityElement)

        // Header whose title is entirely aria-hidden is not an accessibility stop
        let quietGroup = try XCTUnwrap(HeaderTitle(header: try XCTUnwrap(p.views[30]), heading: try XCTUnwrap(p.views[31]), tap: nil, apart: []))
        XCTAssertEqual(quietGroup.titleLabel, "")
        let quietView = HeaderTitleView(host: p.navigationHost)
        quietView.update(quietGroup, title: "Quiet")
        XCTAssertFalse(quietView.isAccessibilityElement)

        // iOS menu button overlay takes spoken name, not MenuHost.title(of:)
        let overlay = try XCTUnwrap(p.menus.overlays[20])
        XCTAssertEqual(overlay.accessibilityLabel, "More")
    }
    #endif

    func testVisibleInlineImageInHiddenParagraphIsExposedInNamesWithoutBadgeText() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["background_color": [30.0, 90.0, 220.0, 255.0]]],
            ["op": "create", "id": 2, "kind": "text", "style": ["font_size": 18, "visibility": "hidden"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 40.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 40.0],
        ]))
        p.apply(wire(#"{"ops":[{"op":"paragraph","id":2,"runs":[{"id":3,"parent":2,"paint":true,"props":{"text":"Secret"},"style":{"font_size":18,"visibility":"hidden"}},{"id":4,"parent":2,"paint":true,"props":{"text":"￼","inlineBox":"12 12 0 0","accessibilityLabel":"Star"},"style":{"font_size":18,"visibility":"hidden"}}]}]}"#))
        let box = try XCTUnwrap(p.views[1])
        let para = try XCTUnwrap(p.views[2])
        XCTAssertTrue(para.accessibilityExposed, "visible inline image exposes its hidden paragraph")
        XCTAssertFalse(para.paintsVisibleInlineRun, "inline image placeholder paints no text ink")
        XCTAssertFalse(para.paintsParagraph)
        XCTAssertFalse(para.hiddenWhole)
        XCTAssertTrue(exposed(para))
        XCTAssertEqual(label(para), "Star")
        XCTAssertEqual(box.exposedContent(naming: true), "Star")
        XCTAssertNil(BadgeFace(box: box), "BadgeFace must not draw a hidden paragraph's inline image label as text")

        // Hiding the inline image box itself removes the paragraph from accessibility again.
        p.apply(wire(#"{"ops":[{"op":"paragraph","id":2,"runs":[{"id":3,"parent":2,"paint":true,"props":{"text":"Secret"},"style":{"font_size":18,"visibility":"hidden"}},{"id":4,"parent":2,"paint":true,"props":{"text":"￼","inlineBox":"12 12 0 0","inlineBoxHidden":"true","accessibilityLabel":"Star"},"style":{"font_size":18,"visibility":"hidden"}}]}]}"#))
        XCTAssertFalse(para.accessibilityExposed)
        XCTAssertTrue(para.hiddenWhole)
        XCTAssertFalse(exposed(para))
        XCTAssertEqual(box.exposedContent(naming: true), "")
    }

    #if os(macOS)
    func testMacInlineLinkNamedByLabelledByReflectsTargetChanges() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "props": ["id": "target", "text": "Old title"], "style": ["font_size": 16]],
            ["op": "create", "id": 2, "kind": "text", "style": ["font_size": 16]],
            ["op": "roots", "ids": [1, 2]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 24.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 30.0, "w": 200.0, "h": 24.0],
        ]))
        p.apply(wire(#"{"ops":[{"op":"paragraph","id":2,"runs":[{"id":3,"parent":2,"paint":true,"props":{"text":"Open","href":"/open","accessibilityLabelledBy":"target"},"style":{"font_size":16}}]}]}"#))
        let para = try XCTUnwrap(p.views[2])
        let cached = try XCTUnwrap((para.textAccessibilityChildren() as? [NSAccessibilityElement])?.first)
        XCTAssertEqual(cached.accessibilityLabel(), "Old title")
        XCTAssertEqual(cached.accessibilityAttributeValue(.description) as? String, "Old title")

        // Mutate the referenced target without changing the link paragraph's own runs.
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["text": "Updated title"]]]))
        let same = try XCTUnwrap((para.textAccessibilityChildren() as? [NSAccessibilityElement])?.first)
        XCTAssertTrue(same === cached, "paragraph keeps its cached inline accessibility element")
        XCTAssertEqual(same.accessibilityLabel(), "Updated title")
        XCTAssertEqual(same.accessibilityAttributeValue(.description) as? String, "Updated title")
        let ax = try XCTUnwrap(p.axElements(roots: [p.viewport])["elements"] as? [[String: Any]])
        XCTAssertEqual(ax.first { $0["id"] as? UInt32 == 3 }?["name"] as? String, "Updated title")
    }

    func testMacGroupParagraphDoesNotDuplicateAContainerLinksWords() throws {
        let p = presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "props": ["accessibilityRole": "status"], "style": ["font_size": 16]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 30.0],
        ]))
        p.apply(wire(#"{"ops":[{"op":"paragraph","id":1,"runs":[{"id":2,"parent":1,"paint":true,"props":{"text":"See "},"style":{"font_size":16}},{"id":3,"parent":1,"paint":false,"props":{"href":"/docs"},"style":{"font_size":16}},{"id":4,"parent":3,"paint":false,"props":{},"style":{"font_size":16}},{"id":5,"parent":4,"paint":true,"props":{"text":"the docs"},"style":{"font_size":16}},{"id":6,"parent":1,"paint":true,"props":{"text":" now."},"style":{"font_size":16}}]}]}"#))
        let status = try XCTUnwrap(p.views[1])
        let children = try XCTUnwrap(status.textAccessibilityChildren() as? [NSAccessibilityElement])
        XCTAssertEqual(children.map { $0.accessibilityRole() }, [.staticText, .link, .staticText])
        XCTAssertEqual(children.map { $0.accessibilityLabel() }, ["See ", "the docs", " now."])
    }
    #endif
}
