#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// A search with results keeps a draft, text its `input` action did not assign to its `value`, as an ordinary search
/// does (`SearchKeyboardIOSTests`).
extension SearchLevelsIOSTests {
    func testPairedKeptClosesAndAReopenKeepTheDraft() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try draftFixture()
        // The fixture's field has no `change` action: the host's commit is read where it would send one
        var commits: [String] = []
        try fixture.node("search").handlers.insert("change")
        fixture.session.presenter.onChange = { _, value in commits.append(value) }
        fixture.search.close()
        fixture.settle("the host closes search")
        XCTAssertFalse(fixture.search.controller.isActive)
        try checkDraft(fixture, bar: "xyz", heard: "xyz")
        XCTAssertEqual(commits, ["xyz"], "the end of editing commits the draft")

        try fixture.openQuery("Fuji")
        try checkDraft(fixture, bar: "xyz", heard: "xyz")
        // A person's close that the `cancel` action prevents
        closeDraftFromAgent(fixture)
        try checkDraft(fixture, bar: "xyz", heard: "xyz", cancels: 1)
    }

    func testPairedAcceptedCloseEmptiesTheBarAndTellsTheAppOnce() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try draftFixture()
        try fixture.navigate("/take-query")
        closeDraftFromAgent(fixture)
        try checkDraft(fixture, bar: "", heard: "", empties: 1, cancels: 1)

        // Reopened, the bar stays empty over the value the app kept, and a second close has nothing to clear
        try fixture.openQuery("Fuji")
        try checkDraft(fixture, bar: "", heard: "", empties: 1, cancels: 1)
        closeDraftFromAgent(fixture)
        try checkDraft(fixture, bar: "", heard: "", empties: 1, cancels: 2)
    }

    func testPairedCloseReadsTheDraftOverAnEmptyBinding() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try draftFixture(binding: "")
        let item = fixture.list.navigationItem
        fixture.search.close()
        fixture.settle("the host closes search")
        try checkDraft(fixture, bar: "xyz", binding: "", heard: "xyz")
        XCTAssertFalse(item.hidesSearchBarWhenScrolling)

        try fixture.navigate("/take-query")
        try fixture.openQuery("")
        typeDraft("abc", in: fixture)
        // A search with no `value` at all is told of its emptying as one bound to an empty value is
        try fixture.node("search").props["value"] = nil
        closeDraftFromAgent(fixture)
        try checkDraft(fixture, bar: "", binding: "", heard: "", empties: 1, cancels: 1)
        XCTAssertTrue(item.hidesSearchBarWhenScrolling)
    }

    /// The emptying is later than a value the app wrote before the close, which the bar owed over marked text.
    func testPairedAcceptedCloseEmptiesTheBarOverAValueHeldOverMarkedText() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try draftFixture()
        let editor = fixture.search.bindEditor(), bar = fixture.search.controller.searchBar
        editor.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0))
        waitFor("the app hears the marked text") { self.draftSlots(fixture)["heard"] as? String == "xyzに" }
        XCTAssertTrue(fixture.session.navigate("/new-query"))
        XCTAssertEqual(try fixture.value(), "newer")
        XCTAssertEqual(bar.text, "xyzに")
        XCTAssertNotNil(editor.markedTextRange)
        // A field with no action: the close runs nothing whose projection would show the owed value before the bar
        // settles
        try fixture.node("search").handlers.subtract(["cancel", "input"])
        // The person's Cancel: the agent's Back ends the composition before it closes the search
        fixture.search.searchBarCancelButtonClicked(bar)
        fixture.settle("Cancel dismisses search")
        XCTAssertFalse(fixture.search.controller.isActive)
        try checkDraft(fixture, bar: "", binding: "newer", heard: "xyzに")
    }

    func testAKeptQueryStaysInTheSearchFieldAsItCloses() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try boot(regular: true, detailSearch: true)
        try fixture.openQuery("Fuji")
        XCTAssertEqual(textDrawnDuringCancel(in: fixture), ["Fuji"], "the visible field keeps its query throughout dismissal")
        XCTAssertEqual(fixture.search.controller.searchBar.text, "Fuji")
        XCTAssertEqual(fixture.count("cancelCount"), 1)
        XCTAssertEqual(fixture.count("emptyEdits"), 0)
    }

    func testPairedCancelShowsTheMarkedDraftThroughDismissalBeforeClearingIt() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try draftFixture(detail: true)
        try fixture.navigate("/take-query")
        let editor = fixture.search.bindEditor()
        editor.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0))
        waitFor("the app hears the marked text") { self.draftSlots(fixture)["heard"] as? String == "xyzに" }
        XCTAssertTrue(fixture.session.navigate("/new-query"))
        try checkDraft(fixture, bar: "xyzに", binding: "newer", heard: "xyzに")
        XCTAssertNotNil(editor.markedTextRange)

        XCTAssertEqual(textDrawnDuringCancel(in: fixture), ["xyzに"], "the visible field keeps the draft throughout dismissal")
        XCTAssertFalse(fixture.search.controller.isActive)
        try checkDraft(fixture, bar: "", binding: "newer", heard: "", empties: 1, cancels: 1)
    }

    private func textDrawnDuringCancel(in fixture: Fixture) -> Set<String> {
        let search = fixture.search, controller = search.controller, bar = controller.searchBar
        var drawnText: Set<String> = []
        let sampler = SearchFrameSampler {
            let field = bar.searchTextField
            guard controller.isBeingDismissed, field.window != nil, !field.isHidden,
                  let drawn = field.layer.presentation(), drawn.opacity > 0, drawn.bounds.width > 48 else { return }
            drawnText.insert(field.text ?? "")
        }
        search.searchBarCancelButtonClicked(bar)
        fixture.settle("the search closes")
        sampler.stop()
        return drawnText
    }

    func testPairedCancelThatFocusesTheFieldReopensTheSearchWithItsDraft() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try draftFixture()
        try fixture.navigate("/refocus")
        XCTAssertNil(fixture.agent.back()["error"])
        waitFor("the prevented close's cancel reopens the search", facts: { fixture.searchFacts }) {
            fixture.search.controller.isActive && !fixture.search.dismissing && !fixture.agent.nativeInFlight()
        }
        try checkDraft(fixture, bar: "xyz", heard: "xyz", cancels: 1)

        // A `cancel` that also writes the value reopens the search with what it wrote
        try fixture.navigate("/cancel-writes")
        XCTAssertNil(fixture.agent.back()["error"])
        waitFor("the second close's cancel reopens the search", facts: { fixture.searchFacts }) {
            fixture.search.controller.isActive && !fixture.search.dismissing && !fixture.agent.nativeInFlight()
        }
        try checkDraft(fixture, bar: "newer", binding: "newer", heard: "xyz", cancels: 2)
    }

    func testPairedReopenSupersedesACloseWithADraftOrAnOwedValue() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try draftFixture()
        let search = fixture.search, controller = search.controller, bar = controller.searchBar
        for writes in [false, true] {
            search.willDismissSearchController(controller)
            XCTAssertTrue(search.dismissing)
            bar.text = "" // UIKit empties the bar before the close settles.
            if writes {
                XCTAssertTrue(fixture.session.navigate("/new-query"))
                XCTAssertEqual(try fixture.value(), "newer")
                XCTAssertEqual(bar.text, "")
            }
            search.willPresentSearchController(controller)
            try checkDraft(fixture, bar: writes ? "newer" : "xyz", binding: writes ? "newer" : "Fuji", heard: "xyz")
            search.didPresentSearchController(controller)
        }
    }

    func testDetailSearchKeepsItsDraftAndSelectionThroughAFold() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try draftFixture(detail: true)
        let editor = fixture.search.bindEditor()
        let start = try XCTUnwrap(editor.position(from: editor.beginningOfDocument, offset: 1))
        editor.selectedTextRange = editor.textRange(from: start, to: editor.endOfDocument)
        for regular in [false, true] {
            moveDraft(fixture, regular: regular)
            try checkDraft(fixture, bar: "xyz", heard: "xyz")
        }
        let moved = fixture.search.bindEditor()
        XCTAssertTrue(moved.isFirstResponder)
        XCTAssertEqual(moved.selectedTextRange.flatMap { moved.text(in: $0) }, "yz")
    }

    func testListLocalSearchKeepsItsDraftThroughAFold() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try draftFixture()
        for regular in [false, true] {
            moveDraft(fixture, regular: regular)
            try checkDraft(fixture, bar: "xyz", heard: "xyz")
        }
    }

    func testDetailSearchKeepsItsDraftOnBackFromAResultAfterAFold() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try draftFixture(detail: true)
        try fixture.tap("result-a")
        fixture.settle("the result covers the results")
        try checkDraft(fixture, bar: "xyz", heard: "xyz")
        moveDraft(fixture, regular: false)
        XCTAssertTrue(fixture.split.list.topViewController === fixture.split.detail, fixture.searchFacts)
        try checkDraft(fixture, bar: "xyz", heard: "xyz")
        fixture.split.list.popViewController(animated: true)
        fixture.settle("UIKit returns to the results")
        XCTAssertTrue(fixture.search.results?.visible == true, fixture.searchFacts)
        XCTAssertFalse(fixture.search.bindEditor().isFirstResponder)
        try checkDraft(fixture, bar: "xyz", heard: "xyz")

        // A value the app writes while a result covers the search is the text the search comes back with
        try fixture.tap("result-a")
        fixture.settle("the result covers the results again")
        try fixture.navigate("/new-query")
        fixture.split.list.popViewController(animated: true)
        fixture.settle("UIKit returns to the results")
        XCTAssertTrue(fixture.search.results?.visible == true, fixture.searchFacts)
        try checkDraft(fixture, bar: "newer", binding: "newer", heard: "xyz")
    }

    /// Through a cover or a fold the host keeps the bar's text itself: UIKit may empty the bar before it reports the
    /// dismissal, or, in a field that does not edit, with none.
    func testDetailSearchKeepsItsTextThroughAMoveWhateverUIKitsBarReads() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try draftFixture(detail: true)
        let search = fixture.search, controller = search.controller
        search.prepareCoverMove()
        controller.searchBar.text = ""
        search.willDismissSearchController(controller)
        controller.isActive = false
        fixture.settle("UIKit's dismissal settles")
        try checkDraft(fixture, bar: "xyz", heard: "xyz", cancels: 1)

        try fixture.openQuery("Fuji")
        XCTAssertTrue(search.bindEditor().resignFirstResponder())
        fixture.settle("the field ends editing")
        search.prepareCoverMove()
        controller.searchBar.text = ""
        fixture.host.scheduleSplitProjection()
        waitFor("the text comes back as the owner shows", facts: { fixture.searchFacts }) { controller.searchBar.text == "xyz" }
        try checkDraft(fixture, bar: "xyz", heard: "xyz", cancels: 1)
    }

    /// A script's replacement (`replaceFieldValue` / `replaceFieldRange`) while a paired search close is in flight
    /// advances `queryRevision` so `settlePairedClose` keeps the replacement instead of putting back the pre-close text.
    func testScriptReplacementDuringPairedCloseSurvivesSettlement() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a scene's window") }
        let fixture = try draftFixture()
        let search = fixture.search, controller = search.controller, bar = controller.searchBar
        let input = try fixture.node("search")

        // 1. Script replaces text via `replaceFieldValue` while paired close is dismissing.
        search.searchBarCancelButtonClicked(bar)
        XCTAssertTrue(search.dismissing)
        input.replaceFieldValue("script-paired")
        fixture.settle("paired close settles without overwriting script replacement")
        XCTAssertFalse(controller.isActive)
        XCTAssertEqual(bar.text, "script-paired", "settlePairedClose must preserve replaceFieldValue text")

        // 2. Script replaces text via `replaceFieldRange` while paired close is dismissing.
        try fixture.openQuery("Fuji")
        typeDraft("xyz", in: fixture)
        search.searchBarCancelButtonClicked(bar)
        XCTAssertTrue(search.dismissing)
        input.replaceFieldRange("script-range", selecting: FieldSelection(start: 12, end: 12),
                                fields: fixture.session.presenter.fieldSelections)
        fixture.settle("paired close settles without overwriting replaceFieldRange text")
        XCTAssertFalse(controller.isActive)
        XCTAssertEqual(bar.text, "script-range", "settlePairedClose must preserve replaceFieldRange text")
    }

    private func draftFixture(binding: String = "Fuji", detail: Bool = false) throws -> Fixture {
        let fixture = try boot(regular: true, detailSearch: detail)
        if binding.isEmpty { try fixture.navigate("/suggestions") }
        try fixture.openQuery(binding)
        try fixture.navigate("/draft")
        typeDraft("xyz", in: fixture)
        return fixture
    }

    private func typeDraft(_ text: String, in fixture: Fixture) {
        let editor = fixture.search.bindEditor()
        editor.selectAll(nil)
        if text.isEmpty { editor.deleteBackward() } else { editor.insertText(text) }
        waitFor("the app hears the draft") { self.draftSlots(fixture)["heard"] as? String == text }
        fixture.settle("the draft edit settles")
        XCTAssertEqual(fixture.search.controller.searchBar.text, text)
    }

    private func closeDraftFromAgent(_ fixture: Fixture) {
        XCTAssertNil(fixture.agent.back()["error"])
        fixture.settle("agent Back dismisses search")
        XCTAssertFalse(fixture.search.controller.isActive)
    }

    private func moveDraft(_ fixture: Fixture, regular: Bool) {
        resize(regular: regular)
        waitFor("UIKit changes the split's width class") { fixture.split.controller.isCollapsed != regular }
        fixture.settle("the column handoff completes")
    }

    private func draftSlots(_ fixture: Fixture) -> [String: Any] {
        let state = try? JSONSerialization.jsonObject(with: Data(fixture.session.agent(#"{"op":"state"}"#).utf8)) as? [String: Any]
        return (state?["slots"] as? [String: Any]) ?? [:]
    }

    private func checkDraft(_ fixture: Fixture, bar: String, binding: String = "Fuji", heard: String, empties: Int = 0,
                            cancels: Int = 0, file: StaticString = #filePath, line: UInt = #line) throws {
        XCTAssertEqual(fixture.search.controller.searchBar.text, bar, "the bar's text", file: file, line: line)
        let value = try fixture.value()
        XCTAssertEqual(value, binding, "the bound value", file: file, line: line)
        let slots = draftSlots(fixture)
        XCTAssertEqual(slots["heard"] as? String, heard, "the last input", file: file, line: line)
        XCTAssertEqual(slots["emptyEdits"] as? Int, empties, "empty inputs", file: file, line: line)
        XCTAssertEqual(slots["cancelCount"] as? Int, cancels, "cancels", file: file, line: line)
    }
}
#endif
