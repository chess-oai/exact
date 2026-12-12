#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactGroupedLists

final class GroupedPressIOSTests: GroupedListFixture {
    /// A custom row whose author left its press to the platform shows it as
    /// its cell's highlight, not a dim, through UIKit configuring its cell
    /// again, while the finger stays on it (LLP 1084 §4, LLP 1115.000 D16).
    func testAHeldCustomRowIsItsCellsHighlight() throws {
        let p = presenter { self.model(custom: true) }
        let row = try XCTUnwrap(p.views[21])
        let held = { try XCTUnwrap(try self.cell(p, 21) as? GroupedCell).configurationState.isHighlighted }
        XCTAssertFalse(try held())
        row.pressed = true
        XCTAssertTrue(try held(), "the cell highlights")
        XCTAssertNil(row.layer.animation(forKey: "pressDim"), "the row does not dim")
        let l = try list(p)
        try XCTUnwrap(try cell(p, 21) as? GroupedCell).forcedPressed = false
        var snapshot = l.source.snapshot()
        snapshot.reconfigureItems([21])
        l.source.apply(snapshot, animatingDifferences: false)
        XCTAssertTrue(try held(), "configuring the cell again shows the held press")
        row.pressFollows(inside: false)
        XCTAssertFalse(try held(), "a finger that leaves the row lets it go")
        row.pressFollows(inside: true)
        XCTAssertTrue(try held(), "and one that comes back shows it again")
        row.pressed = false
        XCTAssertFalse(try held(), "the release lets it go")
        XCTAssertNil(row.layer.animation(forKey: "pressDim"))
    }

    /// A tapped custom row whose press is its cell's runs its press with its
    /// cell selected, as UIKit runs a tapped standard row's, and lets go when
    /// the press pushed nothing; a standard row's press is UIKit's own.
    func testATappedCustomRowsPressRunsWithItsCellSelected() throws {
        let p = presenter { self.model(custom: true) }
        let row = try XCTUnwrap(p.views[21]), lists = try XCTUnwrap(p.groupedLists)
        _ = try cell(p, 21)
        var selectedWhilePressed = false
        XCTAssertTrue(lists.pressSelected(row) { selectedWhilePressed = (try? self.cell(p, 21).isSelected) == true })
        XCTAssertTrue(selectedWhilePressed, "selected while its press runs")
        XCTAssertFalse(try cell(p, 21).isSelected, "and let go when it pushed nothing")
        XCTAssertFalse(lists.pressSelected(try XCTUnwrap(p.views[20])) {}, "a standard row's press is UIKit's selection")
    }

    /// A context menu on a custom row whose press is its cell's lifts the
    /// cell, the row's full width with its highlight, as a collection view
    /// lifts its own cell; a row with its own press look lifts itself.
    func testAContextMenuLiftsACustomRowsCell() throws {
        let p = presenter { self.model(custom: true) }
        let lists = try XCTUnwrap(p.groupedLists), row = try XCTUnwrap(p.views[21])
        XCTAssertTrue(lists.cell(carrying: row) === (try cell(p, 21)))
        p.apply(wireBatch([["op": "style", "id": 21, "style": ["text_color": [0, 0, 0, 255], "press_background_color": [0, 0, 255, 255]]]]))
        XCTAssertNil(lists.cell(carrying: row))
    }

    /// The menu lifts such a row's cell over its controller's view, above the list, which clips, as a collection view
    /// lifts its own cell: in a list narrower than the screen (a split's sidebar), the list's edge would cut the grown
    /// cell and its shadow.
    func testAContextMenuLiftsACustomRowsCellOverItsControllersView() throws {
        let p = presenter(inController: true) { self.model(custom: true) }
        defer { window.isHidden = true }
        let row = try XCTUnwrap(p.views[21])
        row.applyProps(set: ["contextPopover": "row-menu"], clear: [])
        p.apply(wireBatch([
            ["op": "create", "id": 40, "kind": "view", "props": ["popover": "auto", "id": "row-menu"], "style": [:], "handlers": []],
            ["op": "create", "id": 41, "kind": "button", "props": ["text": "Archive"], "style": [:], "handlers": ["press"]],
            ["op": "children", "id": 40, "ids": [41]],
            ["op": "children", "id": 1, "ids": [2, 3, 40]],
        ]))
        p.menus.context.sync()
        let cell = try self.cell(p, 21)
        XCTAssertTrue(row.isDescendant(of: cell), "carried into its cell")
        let interaction = try XCTUnwrap(row.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
        let menu = p.menus.context
        let configuration = try XCTUnwrap(menu.contextMenuInteraction(interaction, configurationForMenuAtLocation: CGPoint(x: 20, y: 20)))
        defer { menu.contextMenuInteraction(interaction, willEndFor: configuration, animator: nil) }
        let lifted = try XCTUnwrap(menu.contextMenuInteraction(interaction, configuration: configuration, highlightPreviewForItemWithIdentifier: configuration.identifier))
        XCTAssertTrue(lifted.view === cell, "the cell lifts")
        let container = try XCTUnwrap(LiftTarget.container(of: cell))
        XCTAssertFalse(container === cell.superview, "the controller's view is above the list")
        XCTAssertTrue(lifted.target.container === container, "the cell lifts over the controller's view")
    }

    /// A row that takes a press look of its own while its menu is open
    /// still returns to the cell that lifted it: the cell that shows it,
    /// whatever its press.
    func testALiftedRowsCellStaysItsCarrier() throws {
        let p = presenter { self.model(custom: true) }
        let lists = try XCTUnwrap(p.groupedLists), row = try XCTUnwrap(p.views[21])
        let cell = try self.cell(p, 21)
        XCTAssertTrue(lists.cell(carrying: row) === cell)
        p.apply(wireBatch([["op": "style", "id": 21, "style": ["text_color": [0, 0, 0, 255], "press_background_color": [0, 0, 255, 255]]]]))
        XCTAssertNil(lists.cell(carrying: row), "no longer one to lift")
        XCTAssertTrue(lists.carrier(of: row) === cell, "but still the one to return to")
        XCTAssertNil(lists.carrier(of: try XCTUnwrap(p.views[20])), "a standard row's is UIKit's")
    }

    /// A custom row with a press look of its own shows that look: its cell
    /// takes no highlight.
    func testACustomRowWithItsOwnPressLookTakesNoCellHighlight() throws {
        let p = presenter { self.model(custom: true) }
        p.apply(wireBatch([["op": "style", "id": 21, "style": ["text_color": [0, 0, 0, 255], "press_background_color": [0, 0, 255, 255]]]]))
        let row = try XCTUnwrap(p.views[21])
        row.pressed = true
        XCTAssertFalse(try XCTUnwrap(try cell(p, 21) as? GroupedCell).configurationState.isHighlighted)
        row.pressed = false
    }

    /// A custom row the list does not press (a box with a press handler)
    /// keeps its dim: its cell takes no highlight.
    func testACustomRowTheListDoesNotPressDims() throws {
        let p = presenter {
            var m = self.model(custom: true)
            m.sections[1].rows[1].pressable = false
            return m
        }
        let row = try XCTUnwrap(p.views[21])
        row.pressed = true
        XCTAssertFalse(try XCTUnwrap(try cell(p, 21) as? GroupedCell).configurationState.isHighlighted)
        XCTAssertNotNil(row.layer.animation(forKey: "pressDim"), "the row dims")
        row.pressed = false
    }

    /// In a card-less section, where a cell is clear at rest, a held custom
    /// row's cell draws UIKit's highlight, as a standard row's does.
    func testAHeldCustomRowInACardlessSectionDrawsItsCellsHighlight() throws {
        let p = presenter {
            var m = self.model(custom: true)
            m.sections[1].card = false
            return m
        }
        let row = try XCTUnwrap(p.views[21])
        XCTAssertEqual(try cell(p, 21).backgroundConfiguration?.backgroundColor, .clear)
        row.pressed = true
        XCTAssertNotEqual(try cell(p, 21).backgroundConfiguration?.backgroundColor, .clear, "highlighted on the list's background")
        row.pressed = false
        XCTAssertEqual(try cell(p, 21).backgroundConfiguration?.backgroundColor, .clear)
        // A ground of its own when the cell is configured, then none with no
        // configuration since: the cell reads the row as it is now
        p.apply(wireBatch([["op": "style", "id": 21, "style": ["text_color": [0, 0, 0, 255], "background_color": [255, 255, 255, 255], "written": ["background_color"]]]]))
        let configured = try cell(p, 21), l = try list(p)
        var snapshot = l.source.snapshot()
        snapshot.reconfigureItems([21])
        l.source.apply(snapshot, animatingDifferences: false)
        row.style["background_color"] = nil
        row.style["written"] = nil
        XCTAssertTrue(try cell(p, 21) === configured, "the same cell")
        row.pressed = true
        XCTAssertNotEqual(try cell(p, 21).backgroundConfiguration?.backgroundColor, .clear, "highlighted once its ground is gone")
        row.pressed = false
    }

    /// A custom row as tall as the window still shows its press as its
    /// cell's highlight: the dim's exception for a scrim over the window is
    /// the dim's alone.
    func testAWindowTallCustomRowIsItsCellsHighlight() throws {
        let p = presenter(props: ["listStyle": "plain"]) { self.model("plain", custom: true) }
        p.apply(wireBatch([["op": "frame", "id": 21, "x": 0.0, "y": 52.0, "w": 402.0, "h": 860.0]]))
        let row = try XCTUnwrap(p.views[21])
        _ = try cell(p, 21)
        let window = try XCTUnwrap(row.window), shown = row.convert(row.bounds, to: window)
        XCTAssertTrue(shown.width >= window.bounds.width && shown.height >= window.bounds.height * 0.9, "as tall and wide as the window: \(shown)")
        row.pressed = true
        XCTAssertTrue(try XCTUnwrap(try cell(p, 21) as? GroupedCell).configurationState.isHighlighted)
        row.pressed = false
    }

    /// A custom row with a background of its own would cover its cell's
    /// highlight, so it dims instead, as a plain list's row does.
    func testACustomRowWithItsOwnGroundDims() throws {
        let p = presenter { self.model(custom: true) }
        p.apply(wireBatch([["op": "style", "id": 21, "style": ["text_color": [0, 0, 0, 255], "background_color": [255, 255, 255, 255], "written": ["background_color"]]]]))
        let row = try XCTUnwrap(p.views[21])
        row.pressed = true
        XCTAssertFalse(try XCTUnwrap(try cell(p, 21) as? GroupedCell).configurationState.isHighlighted)
        XCTAssertNotNil(row.layer.animation(forKey: "pressDim"), "the row dims")
        row.pressed = false
    }

    func testViewlessNativeRowKeepsTheTitlesColorOwnership() throws {
        var face = ButtonFace()
        face.title = "Profile"
        face.rows.title["written"] = .array([.string("text_color")])
        var model = model()
        model.sections[0].rows[0].titleLook.color = .array([.number(0), .number(255), .number(0), .number(255)])
        let seed = Presenter()
        seed.buttonFace = { _ in face }
        let p = presenter(nativeButtonRow: true, on: seed) { model }
        let row = try XCTUnwrap(p.views[10])
        XCTAssertTrue(row.container.subviews.compactMap { $0 as? NodeView }.isEmpty)
        let native = try cell(p, 10)
        let style: [String: Any] = ["press_color": [0, 0, 255, 255]]
        p.apply(wireBatch([["op": "style", "id": 10, "style": style]]))
        native.isHighlighted = true
        native.setNeedsUpdateConfiguration()
        waitForMainQueue()
        func ink() -> UIColor? {
            (native.contentConfiguration as? UIListContentConfiguration)?.textProperties.color.resolvedColor(with: native.traitCollection)
        }
        XCTAssertEqual(ink(), .green)
        face.rows.title["written"] = nil
        p.controls.facesChanged()
        p.apply(wireBatch([["op": "style", "id": 10, "style": style]]))
        native.setNeedsUpdateConfiguration()
        waitForMainQueue()
        XCTAssertEqual(ink(), .blue)
    }

    /// A tap on a standard row presses it with where the touch lifted, its
    /// `MouseEvent`'s `clientX`/`clientY`; a selection that is no touch (the
    /// keyboard's, VoiceOver's) carries no point.
    func testATapOnAStandardRowCarriesWhereItLifted() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a real touch reaches a scene's window") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "build.mjs --test --ios starts the XCTest touch runner")
        }
        let p = presenter { self.model() }
        window.windowScene = scene
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        var presses: [(id: UInt32, point: CGPoint?, held: String)] = []
        p.onPress = { [weak p] id in presses.append((id, p?.pressPoint, p?.pressHeld ?? "")) }
        let row = try cell(p, 10)
        let touch = try TouchRunner(self)
        touch.waitForWindow(window)
        let point = row.convert(CGPoint(x: row.bounds.midX, y: row.bounds.midY), to: nil)
        XCTAssertEqual(try touch.ask(TouchRunner.aim(point, in: window).merging(["op": "tap"]) { _, new in new })["done"] as? Bool, true)
        waitFor("the tap presses row 10", cap: 5) { !presses.isEmpty }
        XCTAssertEqual(presses.map(\.id), [10])
        let lifted = try XCTUnwrap(presses.first?.point, "the press carries where the touch lifted")
        let client = p.client(point)
        XCTAssertEqual(lifted.x, client.x, accuracy: 1)
        XCTAssertEqual(lifted.y, client.y, accuracy: 1)
        XCTAssertEqual(presses.first?.held, "")
        let l = try list(p)
        l.collectionView(l.collection, didSelectItemAt: try XCTUnwrap(l.source.indexPath(for: 11)))
        XCTAssertEqual(presses.map(\.id), [10, 11])
        XCTAssertNil(presses.last?.point)
    }

    /// A row's press ends the editing under way, unless the row or its
    /// section retains the focus, a carried row's too: then the field stays
    /// first responder and commits only as it resigns.
    func testARowsPressLeavesTheEditingAloneUnderRetainFocus() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a field takes first responder only in the hosted app") }
        for (row, retaining) in [(10, nil), (10, 10), (21, nil), (21, 3)] as [(UInt32, Int?)] {
            let p = presenter { self.model(custom: true) }
            p.apply(wireBatch([
                ["op": "create", "id": 30, "kind": "input", "props": [:], "handlers": ["change", "blur"], "style": ["text_color": [0, 0, 0, 255]]],
                ["op": "frame", "id": 30, "x": 0.0, "y": 800.0, "w": 300.0, "h": 34.0],
                ["op": "roots", "ids": [1, 30]],
            ] + (retaining.map { [["op": "props", "id": $0, "set": ["retainFocus": "true"]]] } ?? [])))
            window.windowScene = scene
            window.makeKeyAndVisible()
            _ = try cell(p, row)
            XCTAssertEqual(host(p).logicalParent(of: try XCTUnwrap(p.views[row])) != nil, row == 21, "row 21 is carried into its cell")
            var events: [String] = []
            p.onPress = { events.append("press \($0)") }
            p.onChange = { events.append("change \($0) \($1)") }
            p.onBlur = { events.append("blur \($0)") }
            let field = try XCTUnwrap(p.views[30]?.field)
            XCTAssertTrue(field.becomeFirstResponder())
            field.text = "Hi"
            p.typed(30, "Hi", input: false)
            XCTAssertTrue(try list(p).select(row))
            let step = "row \(row), retainFocus on \(retaining.map(String.init) ?? "nothing")"
            XCTAssertEqual(field.isFirstResponder, retaining != nil, step)
            field.resignFirstResponder()
            let commit = ["change 30 Hi", "blur 30"], press = ["press \(row)"]
            XCTAssertEqual(events, retaining == nil ? commit + press : press + commit, step)
            window.isHidden = true
        }
    }

    /// Settling focus for a carried button row commits the edit and keeps
    /// the field first responder even when its authored section sets
    /// `retainFocus`.
    func testAPressSettlingItsFocusInACarriedRowCommitsTheEditUnderItsSectionsRetainFocus() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a field takes first responder only in the hosted app") }
        let p = presenter { self.model(custom: true) }
        p.apply(wireBatch([
            ["op": "create", "id": 30, "kind": "input", "props": [:], "handlers": ["change"], "style": ["text_color": [0, 0, 0, 255]]],
            ["op": "frame", "id": 30, "x": 0.0, "y": 800.0, "w": 300.0, "h": 34.0],
            ["op": "props", "id": 3, "set": ["retainFocus": "true"]],
            ["op": "roots", "ids": [1, 30]],
        ]))
        window.windowScene = scene
        window.makeKeyAndVisible()
        _ = try cell(p, 21)
        let row = try XCTUnwrap(p.views[21]), field = try XCTUnwrap(p.views[30]?.field)
        XCTAssertNotNil(host(p).logicalParent(of: row), "the row is carried into its cell")
        var changed: [String] = []
        p.onChange = { changed.append($1) }
        XCTAssertTrue(field.becomeFirstResponder())
        field.text = "Hi"
        p.typed(30, "Hi", input: false)
        row.focusForPress(target: row)?.dispatched()
        XCTAssertEqual(changed, ["Hi"], "settling the focus commits the edit")
        XCTAssertTrue(field.isFirstResponder, "the field stays first responder")
    }

    func testHighlightedTranslationFollowsBoundsIncludingAnInitiallyEmptyCell() throws {
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        for initialWidth in [CGFloat(0), 100] {
            let cell = GroupedCell(frame: CGRect(x: 0, y: 0, width: initialWidth, height: 40))
            window.addSubview(cell)
            defer { cell.removeFromSuperview() }
            cell.activePaint(["press_translate_percent": .array([.number(50), .number(0)])],
                             content: .cell(), enabled: true, protected: (false, false, false))
            var configured = false
            let update = cell.configurationUpdateHandler
            cell.configurationUpdateHandler = { cell, state in
                update?(cell, state)
                configured = true
            }
            cell.forcedPressed = true
            waitFor("the initial highlighted configuration", late: 1, cap: 2) { configured }
            XCTAssertEqual((cell.layer.animation(forKey: "pressTranslation") as? CABasicAnimation)?.toValue as? NSValue,
                           initialWidth == 0 ? nil : NSValue(cgPoint: CGPoint(x: 50, y: 0)))
            cell.bounds.size.width = 200
            cell.layoutSubviews()
            waitForMainQueue()
            let animation = try XCTUnwrap(cell.layer.animation(forKey: "pressTranslation") as? CABasicAnimation)
            XCTAssertEqual((animation.toValue as? NSValue)?.cgPointValue, CGPoint(x: 100, y: 0))
            XCTAssertEqual(animation.duration, .greatestFiniteMagnitude, "native configuration adds no ease")
            cell.forcedPressed = false
            waitFor("the released configuration", late: 1, cap: 2) { cell.layer.animation(forKey: "pressTranslation") == nil }
            XCTAssertNil(cell.layer.animation(forKey: "pressTranslation"))
        }
    }

    func testActiveScaleKeepsTheAuthoredOriginFixed() throws {
        let p = presenter { self.model() }
        let cell = try XCTUnwrap(try cell(p, 10) as? GroupedCell)
        let content = try XCTUnwrap(cell.contentConfiguration as? UIListContentConfiguration)
        cell.activePaint(["press_scale": .number(0.5), "transform_origin": .array([.number(0), .number(0)])],
                         content: content, enabled: true, protected: (false, false, false))
        cell.isHighlighted = true
        cell.setNeedsUpdateConfiguration()
        waitFor("the active scale", late: 1, cap: 2) { abs((cell.layer.presentation()?.sublayerTransform.m11 ?? 1) - 0.5) < 0.001 }
        let transform = try XCTUnwrap(cell.layer.presentation()).sublayerTransform
        let anchor = CGPoint(x: cell.bounds.width * cell.layer.anchorPoint.x, y: cell.bounds.height * cell.layer.anchorPoint.y)
        XCTAssertEqual(anchor.x * (1 - transform.m11) + transform.m41, 0, accuracy: 0.01, "the top-left origin stays fixed")
        XCTAssertEqual(anchor.y * (1 - transform.m22) + transform.m42, 0, accuracy: 0.01)
        XCTAssertEqual(cell.layer.sublayerTransform.m11, 1, "tracking keeps its native geometry")
        cell.isHighlighted = false
    }

    func testPartialActivePropertiesKeepTheNativeHighlightedConfiguration() throws {
        let cases: [NodeStyle] = [
            ["press_scale": .number(0.94)], ["press_opacity_to": .number(0.4)],
            ["press_color": .array([.number(255), .number(0), .number(0), .number(255)])],
        ]
        for style in cases {
            let p = presenter { self.model() }
            let native = try XCTUnwrap(try cell(p, 10) as? GroupedCell)
            let content = try XCTUnwrap(native.contentConfiguration as? UIListContentConfiguration)
            let ground = try XCTUnwrap(native.backgroundConfiguration)
            var highlighted: Bool?
            native.configurationUpdateHandler = { cell, state in
                highlighted = state.isHighlighted
                cell.backgroundConfiguration = ground.updated(for: state)
            }
            native.activePaint(style, content: content, enabled: true, protected: (false, false, false))
            native.isHighlighted = true
            native.setNeedsUpdateConfiguration()
            waitForMainQueue()
            XCTAssertEqual(highlighted, true, "a property override keeps UIKit's native state")
            let expected = ground.updated(for: native.configurationState)
            XCTAssertEqual(native.backgroundConfiguration?.backgroundColor?.resolvedColor(with: native.traitCollection),
                           expected.backgroundColor?.resolvedColor(with: native.traitCollection), "an unwritten background stays native")
            if style["press_color"] == nil {
                let expected = content.updated(for: native.configurationState)
                XCTAssertEqual((native.contentConfiguration as? UIListContentConfiguration)?.textProperties.color.resolvedColor(with: native.traitCollection),
                               expected.textProperties.color.resolvedColor(with: native.traitCollection))
            }
            native.isHighlighted = false
            window.isHidden = true
        }
    }

    func testActiveInkUsesTheLeadingSymbolsColorOwnership() throws {
        for ownsLeading in [false, true] {
            let p = presenter { self.model() }
            let red: [String: Any] = ["text_color": [255, 0, 0, 255], "written": ["text_color"]]
            p.apply(wireBatch([
                ["op": "create", "id": 30, "kind": "image", "props": ["imageSource": "symbol:sf/xmark"], "style": red.merging(["display": "none"]) { _, new in new }],
                ["op": "create", "id": 31, "kind": "image", "props": ["imageSource": "symbol:sf/person.circle", "symbolColorWritten": ownsLeading ? "1" : "0"], "style": ownsLeading ? red : [:]],
                ["op": "create", "id": 33, "kind": "text", "props": ["text": "Profile"], "style": [:]],
                ["op": "create", "id": 32, "kind": "image", "props": ["imageSource": "symbol:forward-chevron"], "style": ownsLeading ? [:] : red],
                ["op": "children", "id": 10, "ids": [30, 31, 33, 32]],
                ["op": "style", "id": 10, "style": ["press_color": [0, 0, 255, 255]]],
            ]))
            let native = try cell(p, 10)
            native.isHighlighted = true
            native.setNeedsUpdateConfiguration()
            waitForMainQueue()
            let content = try XCTUnwrap(native.contentConfiguration as? UIListContentConfiguration)
            XCTAssertEqual(content.image?.renderingMode, ownsLeading ? .alwaysOriginal : .alwaysTemplate)
            XCTAssertEqual(content.textProperties.color.resolvedColor(with: native.traitCollection), .blue)
            if ownsLeading {
                XCTAssertEqual((native as? GroupedCell)?.imageInk?.resolvedColor(with: native.traitCollection), .red)
            } else {
                XCTAssertEqual(content.imageProperties.tintColor?.resolvedColor(with: native.traitCollection), .blue)
            }
            XCTAssertFalse(native.accessories.isEmpty, "the native disclosure accessory stays")
            native.isHighlighted = false
            window.isHidden = true
        }
    }

    func testAStandardCellShowsAuthoredActivePaintWithoutReplacingItsContent() throws {
        let p = presenter { self.model() }
        let native = try cell(p, 10)
        native.isHighlighted = true
        native.setNeedsUpdateConfiguration()
        waitForMainQueue()
        let style: [String: Any] = ["press_background_color": [255, 0, 0, 255], "press_color": [0, 0, 255, 255], "press_opacity_to": 0.4, "press_scale": 0.95]
        p.apply(wireBatch([["op": "style", "id": 10, "style": style]]))
        waitForMainQueue()
        native.setNeedsUpdateConfiguration()
        waitForMainQueue()
        XCTAssertEqual(native.backgroundConfiguration?.backgroundColor?.resolvedColor(with: native.traitCollection), .red)
        XCTAssertEqual((native.contentConfiguration as? UIListContentConfiguration)?.text, "Profile")
        XCTAssertEqual((native.contentConfiguration as? UIListContentConfiguration)?.textProperties.color.resolvedColor(with: native.traitCollection), .blue)
        waitFor("the cell's active presentation", late: 1, cap: 2) {
            guard let shown = native.layer.presentation() else { return false }
            return abs(shown.opacity - 0.4) < 0.01 && abs(shown.sublayerTransform.m11 - 0.95) < 0.01
        }
        XCTAssertEqual(native.alpha, 1, "feedback leaves the model opacity and hit testing alone")
        p.apply(wireBatch([["op": "style", "id": 10, "style": [:]]]))
        waitForMainQueue()
        native.setNeedsUpdateConfiguration()
        waitForMainQueue()
        XCTAssertNotEqual(native.backgroundConfiguration?.backgroundColor?.resolvedColor(with: native.traitCollection), .red)
        XCTAssertEqual(native.alpha, 1, accuracy: 0.001)
        XCTAssertEqual(native.transform.a, 1, accuracy: 0.001)
        native.isHighlighted = false
    }

    /// A class change that changes only `:active`'s `transition` configures
    /// the row again, so its next press goes in on the new timing.
    func testAChangedPressTimingReachesAMountedStandardRow() throws {
        let p = presenter { self.model() }
        let native = try XCTUnwrap(try cell(p, 10) as? GroupedCell)
        func timed(_ seconds: Double) -> [String: Any] {
            let item: [Any] = [seconds, 0, 0, 0, 0, 0.58, 1]
            return ["press_translate": [0, 5], "press_timing": [[0, 0, 0, item, 0], [0, 0, 0, item, 0]]]
        }
        func press(_ down: Bool) {
            native.isHighlighted = down
            native.setNeedsUpdateConfiguration()
        }
        let going = { (native.layer.animation(forKey: "pressTranslation") as? CABasicAnimation)?.duration }
        p.apply(wireBatch([["op": "style", "id": 10, "style": timed(0.06)]]))
        waitForMainQueue()
        press(true)
        waitFor("the first press", late: 1, cap: 2) { going() == 0.06 }
        press(false)
        // Settled, so the next press starts afresh rather than reversing it.
        waitFor("its release", late: 1, cap: 2) { !native.activeMotion.down && native.activeMotion.translate.settled(at: CACurrentMediaTime()) }
        p.apply(wireBatch([["op": "style", "id": 10, "style": timed(0.5)]]))
        waitForMainQueue()
        press(true)
        waitFor("the second press", late: 1, cap: 2) { going() != nil && going() != 0.06 }
        XCTAssertEqual(try XCTUnwrap(going()), 0.5, accuracy: 1e-9)
        press(false)
    }

    func testAHeldStateUsesTheStandardCellsHighlight() throws {
        let p = presenter { self.model() }
        let row = try XCTUnwrap(p.views[10]), native = try cell(p, 10)
        XCTAssertEqual(row.hold("active", dropped: nil).held, "active")
        defer { _ = row.hold(nil, dropped: nil) }
        p.apply(wireBatch([["op": "style", "id": 10, "style": ["press_background_color": [255, 0, 0, 255]]]]))
        waitFor("the held native cell", late: 1, cap: 2) {
            native.backgroundConfiguration?.backgroundColor?.resolvedColor(with: native.traitCollection) == .red
        }
    }

    func testInkWrittenBelowTheRowStaysOwnedUntilItStartsInheriting() throws {
        var m = model()
        m.sections[0].rows[0].titleLook.color = .array([.number(0), .number(255), .number(0), .number(255)])
        let p = presenter { m }
        let native = try cell(p, 10)
        let font = (native.contentConfiguration as? UIListContentConfiguration)?.textProperties.font
        p.apply(wireBatch([
            ["op": "create", "id": 101, "kind": "text", "props": ["text": "Profile"], "style": ["text_color": [0, 255, 0, 255], "written": ["text_color"]]],
            ["op": "children", "id": 10, "ids": [101]],
            ["op": "style", "id": 10, "style": ["text_color": [0, 255, 0, 255], "written": ["text_color"], "press_background_color": [255, 0, 0, 255], "press_color": [0, 0, 255, 255]]],
        ]))
        native.isHighlighted = true
        native.setNeedsUpdateConfiguration()
        waitFor("the row's authored active ground", late: 1, cap: 2) {
            native.backgroundConfiguration?.backgroundColor?.resolvedColor(with: native.traitCollection) == .red
        }
        XCTAssertEqual((native.contentConfiguration as? UIListContentConfiguration)?.textProperties.color.resolvedColor(with: native.traitCollection), .green)
        p.apply(wireBatch([["op": "style", "id": 101, "style": ["text_color": [0, 255, 0, 255]]]]))
        waitFor("the title inheriting the active ink", late: 1, cap: 2) {
            (native.contentConfiguration as? UIListContentConfiguration)?.textProperties.color.resolvedColor(with: native.traitCollection) == .blue
        }
        XCTAssertEqual((native.contentConfiguration as? UIListContentConfiguration)?.textProperties.font, font)
        native.isHighlighted = false
    }

    func testHoldingACustomPlainRowHidesAdjacentSeparatorsUntilReleased() throws {
        let p = presenter {
            GroupedListModel(style: "plain", sections: [
                .init(view: 2, header: nil, footer: nil, rows: [
                    Row(view: 20, custom: true, pressable: true),
                    Row(view: 21, custom: true, pressable: true),
                    Row(view: 22, custom: true, pressable: true),
                ]),
            ])
        }
        p.apply(wireBatch([
            ["op": "create", "id": 22, "kind": "view", "handlers": ["press"]],
            ["op": "children", "id": 2, "ids": [20, 21, 22]],
            ["op": "frame", "id": 20, "x": 0.0, "y": 0.0, "w": 380.0, "h": 69.0],
            ["op": "frame", "id": 21, "x": 0.0, "y": 69.0, "w": 380.0, "h": 69.0],
            ["op": "frame", "id": 22, "x": 0.0, "y": 138.0, "w": 380.0, "h": 69.0],
        ]))
        let l = try list(p)
        l.collection.layoutIfNeeded()
        func separators() -> [UIView] {
            l.collection.subviews.filter { String(describing: type(of: $0)).contains("Separator") }
        }
        let middle = try cell(p, 21)
        let row = try XCTUnwrap(p.views[21])
        let adjacent = { () -> [UIView] in
            let frame = middle.frame
            return separators().filter { abs($0.frame.maxY - frame.minY) < 2 || abs($0.frame.maxY - frame.maxY) < 2 }
        }
        XCTAssertEqual(adjacent().count, 2, "separators above and below the middle row")
        XCTAssertTrue(adjacent().allSatisfy { !$0.isHidden && $0.alpha > 0.5 }, "separators visible at rest")
        row.pressed = true
        l.collection.layoutIfNeeded()
        XCTAssertTrue(adjacent().allSatisfy { $0.isHidden || $0.alpha < 0.01 }, "separators hide while pressed")
        row.pressed = false
        l.collection.layoutIfNeeded()
        XCTAssertTrue(adjacent().allSatisfy { !$0.isHidden && $0.alpha > 0.5 }, "separators reappear on release")
    }

    func testStandaloneSidebarListDoesNotSelectOnPress() throws {
        let p = presenter {
            GroupedListModel(style: "sidebar", sections: [
                .init(view: 2, header: nil, footer: nil, rows: [Row(view: 20, custom: true, pressable: true)]),
            ])
        }
        let l = try list(p)
        l.collection.layoutIfNeeded()
        let row = try XCTUnwrap(p.views[20])
        row.pressed = true
        XCTAssertNil(l.pressedRow, "standalone sidebar list must not mirror press into selection")
        XCTAssertTrue((l.collection.indexPathsForSelectedItems ?? []).isEmpty)
        row.pressed = false
    }

    func testPressedSelectionClearsWhenRowLosesCellPressOrEntersSidebar() throws {
        var style = "plain"
        let p = presenter {
            GroupedListModel(style: style, sections: [
                .init(view: 2, header: nil, footer: nil, rows: [Row(view: 20, custom: true, pressable: true)]),
            ])
        }
        let l = try list(p)
        l.collection.layoutIfNeeded()
        let row = try XCTUnwrap(p.views[20])
        row.pressed = true
        XCTAssertEqual(l.pressedRow, 20)
        XCTAssertEqual(l.collection.indexPathsForSelectedItems?.count, 1)
        // Row gains its own background while held: loses pressIsCells and clears selection.
        p.apply(wireBatch([["op": "style", "id": 20, "style": ["background_color": [255, 0, 0, 255], "written": ["background_color"]]]]))
        XCTAssertNil(l.pressedRow)
        XCTAssertTrue((l.collection.indexPathsForSelectedItems ?? []).isEmpty)
        // Restore plain cell press, hold again, then switch listStyle to sidebar while held.
        row.pressed = false
        p.apply(wireBatch([["op": "style", "id": 20, "style": [:]]]))
        row.pressed = true
        XCTAssertEqual(l.pressedRow, 20)
        style = "sidebar"
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["listStyle": "sidebar"]]]))
        XCTAssertNil(l.pressedRow)
        XCTAssertTrue((l.collection.indexPathsForSelectedItems ?? []).isEmpty)
        row.pressed = false
    }

    func testPressSelectedHandsOffHeldSelectionCleanly() throws {
        let p = presenter {
            GroupedListModel(style: "plain", sections: [
                .init(view: 2, header: nil, footer: nil, rows: [Row(view: 20, custom: true, pressable: true)]),
            ])
        }
        let l = try list(p)
        l.collection.layoutIfNeeded()
        let row = try XCTUnwrap(p.views[20])
        row.pressed = true
        XCTAssertEqual(l.pressedRow, 20)
        var selectedDuringPress = false
        var pressedDuringPress = true
        let handled = p.groupedLists?.pressSelected(row) {
            row.pressed = false
            pressedDuringPress = row.pressed
            selectedDuringPress = l.collection.indexPathsForSelectedItems?.count == 1
        }
        XCTAssertEqual(handled, true)
        XCTAssertFalse(pressedDuringPress, "row.pressed cleared before press action runs")
        XCTAssertTrue(selectedDuringPress, "held selection stayed selected without deselecting first")
        XCTAssertNil(l.pressedRow)
        XCTAssertTrue((l.collection.indexPathsForSelectedItems ?? []).isEmpty, "selection clears once non-pushing press completes")
    }
}
#endif
