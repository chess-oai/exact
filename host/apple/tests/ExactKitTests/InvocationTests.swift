import XCTest
@testable import ExactKit

/// What a button invokes, as HTML's button activation resolves it
/// (`Invocation`), on both Apple hosts.
final class InvocationTests: XCTestCase {
    private let p = Presenter()

    private func node(_ id: UInt32, _ kind: String, _ props: [String: String]) -> NodeView {
        let v = NodeView(id: id, kind: kind, presenter: p)
        v.props = props
        return v
    }

    /// The table the kernel's resolver reads too
    /// (`kernel/tests/it/fixtures/invocation.tsv`), on a real batch: the two
    /// resolvers cannot drift apart without one of them failing it. A case
    /// that opens a popover is a header's menu button (`HeaderRule`).
    func testAButtonInvokesWhatTheSharedTableSays() throws {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let table = try String(contentsOf: root.appendingPathComponent("kernel/tests/it/fixtures/invocation.tsv"), encoding: .utf8)
        let rows = table.split(separator: "\n", omittingEmptySubsequences: true).filter { !$0.hasPrefix("#") }
            .map { $0.split(separator: "\t", omittingEmptySubsequences: false).map(String.init) }
        func props(_ field: String) -> [String: String] {
            Dictionary(uniqueKeysWithValues: field.split(separator: ";").map {
                let pair = $0.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
                return (String(pair[0]), String(pair[1]))
            })
        }
        var ops: [[String: Any]] = [["op": "create", "id": 1, "kind": "view"]]
        var children: [Int] = []
        var paragraphs: [[String: Any]] = []
        for row in rows where row[0] == "element" || row[0] == "paragraph" {
            let id = Int(row[1])!
            if row[0] == "paragraph" {
                ops.append(["op": "create", "id": id, "kind": "text"])
                let runs = rows.filter { $0[0] == "run" && $0[2] == row[1] }.map { run -> [String: Any] in
                    ["id": Int(run[1])!, "parent": id, "paint": true, "props": props(run[3]).merging(["text": "run"]) { $1 }, "style": [:]]
                }
                paragraphs.append(["op": "paragraph", "id": id, "runs": runs])
            } else {
                ops.append(["op": "create", "id": id, "kind": "view", "props": props(row[2])])
            }
            children.append(id)
        }
        ops += [["op": "children", "id": 1, "ids": children], ["op": "roots", "ids": [1]]] + paragraphs
        p.apply(wireBatch(ops))
        for row in rows where row[0] == "rename" {
            p.apply(wireBatch([["op": "props", "id": Int(row[1])!, "set": ["id": row[2]]]]))
        }
        let cases = rows.filter { $0[0] == "case" }
        ops = []
        for (index, row) in cases.enumerated() {
            var set = props(row[2])
            let kind: String
            switch row[1] {
            case "button": kind = "button"
            case "nativeButton": kind = "control"; set["type"] = "button"
            default: kind = "view"
            }
            ops.append(["op": "create", "id": 100 + index, "kind": kind, "props": set])
            children.append(100 + index)
        }
        ops.append(["op": "children", "id": 1, "ids": children])
        p.apply(wireBatch(ops))
        for (index, row) in cases.enumerated() {
            let why = row[5]
            let got = p.invocation(of: try XCTUnwrap(p.views[UInt32(100 + index)]))
            if row[3] == "-" {
                XCTAssertNil(got, why)
            } else {
                let expect = row[3].split(separator: " ")
                XCTAssertEqual(got?.target.id, UInt32(expect[0]), "\(why): target")
                XCTAssertEqual(got.map { "\($0.action)" }, String(expect[1]), "\(why): action")
            }
            XCTAssertEqual(got?.opensPopover ?? false, row[4] == "menu", "\(why): a menu")
            let source = try XCTUnwrap(p.views[UInt32(100 + index)])
            // Bit 16 is COMMANDS: a popover or a dialog shown modally, or a dialog closed (its Cancel), not only a menu.
            let commands = row[3] != "-" && String(row[3].split(separator: " ")[1]) != "hide"
            XCTAssertEqual(HeaderRule.facts(source, back: nil) & 16 != 0, commands, "\(why): a header's commanding button")
        }
    }

    /// A `commandfor` naming a run of a paragraph names an element, which no
    /// command acts on: nothing falls back to `popovertarget`.
    func testACommandforNamingARunSuppressesTheFallback() {
        let a = node(10, "view", ["id": "a", "popover": "auto"])
        let source = node(1, "button", ["commandfor": "run", "command": "show-popover", "popovertarget": "a"])
        XCTAssertNil(Invocation(of: source) { name in name == "run" ? .run(99) : name == "a" ? .view(a) : nil })
    }

    /// A row closes a dialog in the mode it shows in: `close` a modal one,
    /// `hide-popover` one shown as a popover, and either way a plain popover
    /// only by hiding.
    func testWhatClosesATargetDependsOnHowItShows() {
        let pop = node(10, "view", ["id": "a", "popover": "auto"])
        let dialog = node(11, "view", ["id": "d", "popover": "auto", "semanticTag": "dialog"])
        let elements = ["a": pop, "d": dialog]
        func closes(_ props: [String: String], _ target: NodeView, modally: Bool) -> Bool {
            Invocation(of: node(1, "button", props)) { elements[$0].map { .view($0) } }?.closes(target, modally: modally) ?? false
        }
        XCTAssertTrue(closes(["commandfor": "d", "command": "close"], dialog, modally: true))
        XCTAssertFalse(closes(["commandfor": "d", "command": "hide-popover"], dialog, modally: true))
        XCTAssertTrue(closes(["popovertarget": "d", "popovertargetaction": "hide"], dialog, modally: false))
        XCTAssertFalse(closes(["commandfor": "d", "command": "close"], dialog, modally: false))
        XCTAssertTrue(closes(["popovertarget": "a", "popovertargetaction": "hide"], pop, modally: true))
        XCTAssertFalse(closes(["popovertarget": "a", "popovertargetaction": "hide"], dialog, modally: false), "another target")
    }

    /// A button is pressable for invoking only when it invokes something; one
    /// whose targets are empty leaves the press to its ancestor.
    func testAButtonIsPressableForInvokingOnlyWhenItInvokesSomething() throws {
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "button", "props": ["popovertarget": "a"]],
            ["op": "create", "id": 3, "kind": "button", "props": ["popovertarget": "", "commandfor": ""]],
            ["op": "create", "id": 4, "kind": "button", "props": ["commandfor": "a", "command": "hide-popover"]],
            ["op": "create", "id": 5, "kind": "view", "props": ["id": "a", "popover": "auto"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5]], ["op": "roots", "ids": [1]],
        ]))
        XCTAssertTrue(try XCTUnwrap(p.views[2]).pressable, "it opens a popover")
        XCTAssertFalse(try XCTUnwrap(p.views[3]).pressable, "it names nothing")
        XCTAssertTrue(try XCTUnwrap(p.views[4]).pressable, "a command-only hide is an invoker too")
    }

    /// An `id` several views carry names the first in the authored tree's
    /// order, as `document.getElementById` takes it, whatever their node ids
    /// and wherever UIKit or AppKit holds them: a view deep in an earlier
    /// subtree before a shallow one after it, again after a move, and with
    /// none under a root, the lowest node id. A command naming it says so in
    /// the journal.
    func testAnIdSeveralViewsCarryNamesTheFirstInTreeOrder() {
        let dialog = { (id: Int) -> [String: Any] in ["op": "create", "id": id, "kind": "view", "props": ["id": "edit", "semanticTag": "dialog"]] }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"], ["op": "create", "id": 2, "kind": "view"], ["op": "create", "id": 3, "kind": "view"],
            dialog(4), dialog(5), dialog(9), ["op": "create", "id": 7, "kind": "view", "props": ["id": "only"]],
            ["op": "children", "id": 1, "ids": [2, 7, 5]], ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 3, "ids": [9]],
            ["op": "roots", "ids": [1]],
        ]))
        XCTAssertEqual(p.element(named: "edit")?.id, 9, "under 2, before 5; 4 is under no root")
        XCTAssertEqual(p.element(named: "only")?.id, 7)
        XCTAssertNil(p.element(named: "none"))
        XCTAssertEqual(p.duplicateNote("showModal", "edit"), "showModal \"edit\": 2 elements have that id; it names the first in tree order",
                       "the views under a root")
        XCTAssertNil(p.duplicateNote("showModal", "only"))
        p.apply(wireBatch([["op": "children", "id": 1, "ids": [5, 2, 7]]]))
        XCTAssertEqual(p.element(named: "edit")?.id, 5, "moved before 2")
        p.apply(wireBatch([["op": "children", "id": 1, "ids": [2, 7]], ["op": "children", "id": 2, "ids": []], ["op": "destroy", "id": 5]]))
        XCTAssertEqual(p.element(named: "edit")?.id, 4, "none under a root: the lowest node id")
    }

    /// An image in a paragraph's text (LLP 1011.002) is one element, though
    /// its paragraph holds a run of it too: an `id` only it carries names its
    /// view, once. Among a paragraph's runs the first in their order is
    /// named, so a run of text before an image names an element no command
    /// acts on, as a `span` before an `img` does on the web.
    func testAnImageInTheTextIsOneElementInItsPlaceAmongTheRuns() {
        let run = { (id: Int, name: String, image: Bool) -> [String: Any] in
            ["id": id, "parent": 20, "paint": true, "props": image ? ["id": name, "text": "\u{fffc}", "inlineBox": "12 12 0 0"] : ["id": name, "text": "run"]]
        }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"], ["op": "create", "id": 20, "kind": "text"],
            ["op": "create", "id": 21, "kind": "image", "props": ["id": "picture"]], ["op": "create", "id": 23, "kind": "image", "props": ["id": "late"]],
            ["op": "children", "id": 20, "ids": [21, 23]], ["op": "children", "id": 1, "ids": [20]], ["op": "roots", "ids": [1]],
            ["op": "paragraph", "id": 20, "runs": [run(21, "picture", true), run(22, "late", false), run(23, "late", true)]],
        ]))
        XCTAssertEqual(p.element(named: "picture")?.id, 21, "its view")
        XCTAssertNil(p.duplicateNote("showPopover source", "picture"), "one element")
        XCTAssertNotNil(p.named("late"))
        XCTAssertNil(p.element(named: "late"), "the run of text before the image")
        XCTAssertEqual(p.duplicateNote("showModal", "late"), "showModal \"late\": 2 elements have that id; it names the first in tree order")
        p.apply(wireBatch([["op": "paragraph", "id": 20, "runs": [run(21, "picture", true), run(23, "late", true), run(22, "late", false)]]]))
        XCTAssertEqual(p.element(named: "late")?.id, 23, "the image before the run of text")
    }
}
