// @ref LLP 1104 D3–D6: configured UIKit geometry and the first-frame seam.
#if os(iOS)
import UIKit
import CExact
import CoreText
import ExactCore
import XCTest
@testable import ExactKit
@testable import ExactMarkdown

final class NativeFieldsIOSTests: XCTestCase {
    // scripts/fixtures/fieldless.contract: no data or module, so preparation must still supply a
    // valid control environment even when no control is in the plan; its `hr` is a hairline,
    // which the display's scale resolves (LLP 1115.000 D10.3).
    private func fieldlessPlan() throws -> Data { try fixturePlan("FIELDLESS") }

    func testInitialSelectedPlanLaunchAndReplacementOfARunningFieldlessPlan() throws {
        let app = ExactApp.shared, fieldless = try fieldlessPlan()
        let previous = app.lastPlan.map { ExactGeneration(plan: $0, assets: app.resolver, token: app.selectedToken, module: app.lastModule) }
        app.installInitial(ExactGeneration(plan: fieldless, assets: AssetResolver(root: app.assetRoot)))
        let session = app.makeSession(label: "selected-fieldless")
        session.presenter.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        defer {
            session.destroy()
            if let previous { app.installInitial(previous) }
            else {
                app.installInitial(ExactGeneration(plan: fieldless, assets: app.resolver, token: 1104))
                _ = app.fallBackFromInitial(reason: "test cleanup")
            }
        }
        XCTAssertNil(session.boot(size: CGSize(width: 400, height: 800)).error)
        XCTAssertTrue(session.presenter.views.values.contains { $0.props["testId"] == "fieldless" })
        XCTAssertTrue(session.apply(fieldless))
        XCTAssertTrue(session.presenter.views.values.contains { $0.props["testId"] == "fieldless" })
        XCTAssertEqual(session.fieldChrome.presentedProvisional, 0)
    }

    /// LLP 1104 D5: a first screen with no field measures no field's chrome.
    /// The boot registers the control font, and the first field to ask is
    /// measured then, before its answer, so its first layout is exact.
    func testABootWithNoFieldMeasuresNoFieldsChrome() throws {
        let app = ExactApp.shared, fieldless = try fieldlessPlan()
        let previous = app.lastPlan.map { ExactGeneration(plan: $0, assets: app.resolver, token: app.selectedToken, module: app.lastModule) }
        app.installInitial(ExactGeneration(plan: fieldless, assets: AssetResolver(root: app.assetRoot)))
        let session = app.makeSession(label: "fieldless-chrome")
        session.presenter.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        defer {
            session.destroy()
            if let previous { app.installInitial(previous) }
            else {
                app.installInitial(ExactGeneration(plan: fieldless, assets: app.resolver, token: 1104))
                _ = app.fallBackFromInitial(reason: "test cleanup")
            }
        }
        XCTAssertNil(session.boot(size: CGSize(width: 400, height: 800)).error)
        let engine = session.text.measuring
        let id = try XCTUnwrap(Owner.shared.sync { engine.platformControlID }, "the boot registered the control font")
        let cache = session.fieldChrome, body = cache.body
        XCTAssertEqual(cache.misses, 0)
        let request = ExactFieldChromeRequest(kind: 0, control_size: 2, family_id: id, size: Float(body.pointSize), weight: UInt16(TextEngine.controlWeight(body)), italic: 0)
        let chrome = cache.answer(request, font: body)
        XCTAssertEqual(cache.misses, 1, "nothing was measured at boot")
        XCTAssertEqual(chrome.provisional, 0)
        XCTAssertGreaterThanOrEqual(chrome.minimum_height, Float(body.lineHeight))
    }

    /// LLP 1115.000 D10.3: a booted session tells the kernel its display's
    /// scale with the page's facts, so the plan's `hr` is one device pixel
    /// of this simulator's display (a third of a point at 3x, where a plan
    /// that is never told stays at a whole point), and a drive's `prefer
    /// display-scale` moves it in the next batch.
    func testABootedSessionTellsItsDisplaysScaleAndAHairlineFollows() throws {
        let app = ExactApp.shared, fieldless = try fieldlessPlan()
        let previous = app.lastPlan.map { ExactGeneration(plan: $0, assets: app.resolver, token: app.selectedToken, module: app.lastModule) }
        app.installInitial(ExactGeneration(plan: fieldless, assets: AssetResolver(root: app.assetRoot)))
        let session = app.makeSession(label: "display-scale")
        session.presenter.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        defer {
            PageFacts.agentDisplayScale = nil
            session.destroy()
            if let previous { app.installInitial(previous) }
            else {
                app.installInitial(ExactGeneration(plan: fieldless, assets: app.resolver, token: 1104))
                _ = app.fallBackFromInitial(reason: "test cleanup")
            }
        }
        XCTAssertNil(session.boot(size: CGSize(width: 400, height: 800)).error)
        session.tellPage()
        let display = Double(session.presenter.viewport.traitCollection.displayScale)
        XCTAssertEqual(PageFacts.displayScale(session.presenter.viewport), display)
        func edge() throws -> Double {
            let rule = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "rule" })
            return try XCTUnwrap(rule.style["border_width_top"]?.number)
        }
        XCTAssertEqual(try edge(), 1 / display, accuracy: 1e-4, "one device pixel of a \(display)x display")
        let rule = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "rule" })
        XCTAssertEqual(Double(rule.frame.height), 1 / display, accuracy: 1e-4, "and laid out as one")
        // The drive's scale stands in; the session hears the change and tells the kernel.
        PageFacts.agentDisplayScale = display == 2 ? 3 : 2
        session.tellPage()
        XCTAssertEqual(try edge(), display == 2 ? 1.0 / 3 : 0.5, accuracy: 1e-4)
        PageFacts.agentDisplayScale = nil
        session.tellPage()
        XCTAssertEqual(try edge(), 1 / display, accuracy: 1e-4, "the display's again")
    }

    func testProvisionalBatchKeepsUpdatesWithholdsGeometryAndIsCounted() throws {
        let session = ExactApp.shared.makeSession(label: "provisional-publication")
        defer { session.destroy() }
        session.presenter.apply(Batch.decode(try JSONSerialization.data(withJSONObject: ["ops": [
            ["op": "create", "id": 1103, "kind": "view"],
            ["op": "frame", "id": 1103, "x": 1, "y": 2, "w": 3, "h": 4],
            ["op": "roots", "ids": [1103]]
        ]])))
        // Rust withholds frame/content ops at publication after three failed passes.
        let bytes = try JSONSerialization.data(withJSONObject: ["layoutProvisional": true, "error": "chrome did not settle", "ops": [
            ["op": "create", "id": 1104, "kind": "view", "props": ["testId": "provisional"]],
            ["op": "props", "id": 1103, "set": ["testId": "kept"], "clear": []],
            ["op": "roots", "ids": [1103, 1104]]
        ]])
        let batch = Batch.decode(bytes)
        XCTAssertTrue(batch.layoutProvisional)
        session.presenter.apply(batch)
        XCTAssertEqual(session.fieldChrome.presentedProvisional, 1)
        XCTAssertEqual(session.presenter.views[1104]?.frame, .zero)
        XCTAssertEqual(session.presenter.views[1103]?.frame, CGRect(x: 1, y: 2, width: 3, height: 4))
        XCTAssertEqual(session.presenter.views[1103]?.props["testId"], "kept")
    }

    func testChromeCacheCoversKindsFontsAndTraits() {
        let cache = FieldChromeCache()
        let traits = UITraitCollection(traitsFrom: [.init(preferredContentSizeCategory: .large), .init(displayScale: 3)])
        cache.configure(traits)
        let engine = TextEngine(resolve: { _ in nil })
        let id: UInt16 = 9
        engine.registerControlFont(cache.body, family: id)
        for size in [11, 17, 26, 34] {
            for family in [Int(id), 4] {
                for kind in UInt8(0)...UInt8(3) {
                    let request = ExactFieldChromeRequest(kind: kind, control_size: 2, family_id: UInt16(family), size: Float(size), weight: 400, italic: 0)
                    let font = engine.font(size: CGFloat(size), weight: 400, family: family, italic: false)
                    let misses = cache.misses
                    let first = cache.answer(request, font: font)
                    XCTAssertEqual(cache.misses, misses + 1, "measured when first asked")
                    let exact = cache.answer(request, font: font)
                    XCTAssertEqual(cache.misses, misses + 1)
                    XCTAssertEqual(first.provisional, 0, "a miss is measured before it is answered")
                    XCTAssertEqual([first.top, first.right, first.bottom, first.left, first.minimum_height],
                                   [exact.top, exact.right, exact.bottom, exact.left, exact.minimum_height])
                    XCTAssertEqual(exact.provisional, 0)
                    if kind != 3 {
                        // A search field is UIKit's search field, its clear
                        // button's room kept (LLP 1115).
                        let control: UITextField
                        if kind == 2 {
                            let search = UISearchTextField()
                            search.clearButtonMode = .always
                            control = search
                        } else {
                            control = UITextField()
                            control.borderStyle = .roundedRect
                        }
                        control.font = font
                        control.isSecureTextEntry = kind == 1
                        control.text = "Hg"
                        XCTAssertGreaterThanOrEqual(exact.minimum_height, Float(font.lineHeight))
                        // Probe constrained frames independently of the cache,
                        // from the platform floor through an authored tall box.
                        for height in [CGFloat(exact.minimum_height), 60, 90] {
                            let bounds = CGRect(x: 0, y: 0, width: 240, height: height)
                            let rect = control.textRect(forBounds: bounds)
                            // The ABI is f32; UIKit's frame arithmetic is f64.
                            XCTAssertEqual(exact.left, Float(rect.minX), accuracy: 0.00001)
                            XCTAssertEqual(exact.right, Float(bounds.maxX - rect.maxX), accuracy: 0.00001)
                            XCTAssertEqual(exact.top, Float(rect.minY), accuracy: 0.00001)
                            XCTAssertEqual(exact.bottom, Float(bounds.maxY - rect.maxY), accuracy: 0.00001)
                        }
                    } else {
                        let view = TextArea()
                        view.configureNativeChrome(true)
                        XCTAssertEqual(exact.left, Float(view.textContainerInset.left))
                        XCTAssertEqual(exact.top, Float(view.textContainerInset.top))
                        XCTAssertEqual(exact.minimum_height, 0)
                    }
                }
            }
        }
        let request = ExactFieldChromeRequest(kind: 0, control_size: 2, family_id: id, size: 17, weight: 400, italic: 0)
        let font = engine.font(size: 17, weight: 400, family: Int(id), italic: false)
        cache.configure(.init(traitsFrom: [traits, .init(preferredContentSizeCategory: .accessibilityExtraExtraExtraLarge), .init(legibilityWeight: .bold)]))
        let misses = cache.misses
        let large = cache.answer(request, font: font)
        XCTAssertEqual(cache.misses, misses + 1, "traits form part of the key")
        XCTAssertEqual(large.provisional, 0)
        XCTAssertEqual(cache.answer(request, font: font).provisional, 0)
        XCTAssertEqual(cache.misses, misses + 1)
        cache.presented(false)
        XCTAssertEqual(cache.presentedProvisional, 0)
        cache.presented(true)
        XCTAssertEqual(cache.presentedProvisional, 1, "count presented batches, independent of kernel relayouts")
    }
    /// LLP 1116.005 D2: a field in a grouped list's row (the kind's cell
    /// bit) is measured as UIKit's borderless field, a textarea there as the
    /// text view with its own space above and below and none at its sides,
    /// where the cell's other text starts.
    func testChromeForAFieldInAListsCellIsTheBorderlessField() {
        let cache = FieldChromeCache()
        cache.configure(UITraitCollection { $0.preferredContentSizeCategory = .large; $0.displayScale = 3 })
        let engine = TextEngine(resolve: { _ in nil })
        let id: UInt16 = 9
        engine.registerControlFont(cache.body, family: id)
        let font = engine.font(size: 17, weight: 400, family: Int(id), italic: false)
        for kind in [UInt8(0), 1] {
            let chrome = cache.answer(ExactFieldChromeRequest(kind: kind | FieldChromeCache.cell, control_size: 2, family_id: id, size: 17, weight: 400, italic: 0), font: font)
            XCTAssertEqual(chrome.provisional, 0)
            let plain = UITextField()
            plain.borderStyle = .none
            plain.font = font
            plain.isSecureTextEntry = kind == 1
            plain.text = "Hg"
            let bounds = CGRect(x: 0, y: 0, width: 240, height: CGFloat(chrome.minimum_height))
            let rect = plain.textRect(forBounds: bounds)
            XCTAssertEqual(chrome.left, Float(rect.minX), accuracy: 0.00001)
            XCTAssertEqual(chrome.right, Float(bounds.maxX - rect.maxX), accuracy: 0.00001)
            XCTAssertGreaterThanOrEqual(chrome.minimum_height, Float(font.lineHeight))
            let rounded = cache.answer(ExactFieldChromeRequest(kind: kind, control_size: 2, family_id: id, size: 17, weight: 400, italic: 0), font: font)
            XCTAssertLessThan(chrome.left, rounded.left, "no rounded rect's inset: the text starts at the cell's margin")
            XCTAssertLessThan(chrome.minimum_height, rounded.minimum_height)
        }
        let area = cache.answer(ExactFieldChromeRequest(kind: 3 | FieldChromeCache.cell, control_size: 2, family_id: id, size: 17, weight: 400, italic: 0), font: font)
        let standard = UITextView()
        XCTAssertEqual(area.provisional, 0)
        XCTAssertEqual([area.left, area.right], [0, 0])
        XCTAssertEqual(area.top, Float(standard.textContainerInset.top))
        XCTAssertEqual(area.bottom, Float(standard.textContainerInset.bottom))
    }
    /// LLP 1116.005 D2: a field the kernel publishes as a grouped row's
    /// (`cell`) is UIKit's borderless field, the cell being the field: no
    /// rounded rect, the editor over the whole box at the published insets.
    /// A textarea there has no line or corners. `appearance: none` is still
    /// the author's bare box, and a field leaving the row is a field again.
    func testAFieldInAGroupedRowIsBorderlessInItsCell() throws {
        let session = ExactApp.shared.makeSession(label: "cell-field")
        defer { session.destroy() }
        let node = NodeView(id: 1, kind: "input", presenter: session.presenter)
        node.bounds = CGRect(x: 0, y: 0, width: 338, height: 22)
        node.applyProps(set: ["placeholder": "Title"], clear: [])
        node.applyStyle(["font_size": .number(17)])
        node.applyFieldContent(["rect": [0.0, 0.0, 338.0, 22.0], "cell": true])
        let field = try XCTUnwrap(node.field)
        XCTAssertTrue(node.isCellField)
        XCTAssertEqual(field.borderStyle, .none, "no rounded box inside the row")
        XCTAssertEqual(field.frame, node.bounds)
        XCTAssertEqual(field.textRect(forBounds: node.bounds), node.bounds)
        XCTAssertTrue(field.adjustsFontForContentSizeCategory, "still the platform's field: its font follows Dynamic Type")
        XCTAssertEqual(field.attributedPlaceholder?.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? UIColor, .placeholderText)
        node.applyStyle(["font_size": .number(17), "padding_top": .number(1)])
        XCTAssertEqual(field.borderStyle, .none, "a restyle keeps it the cell's")
        node.applyFieldContent(["rect": [7.0, 6.0, 324.0, 22.0]])
        XCTAssertFalse(node.isCellField)
        XCTAssertEqual(field.borderStyle, .roundedRect, "out of the row, the platform's field again")
        node.applyFieldContent(["rect": [0.0, 0.0, 338.0, 22.0], "cell": true])
        node.applyStyle(["appearance": .string("none")])
        XCTAssertEqual(field.borderStyle, .none)
        XCTAssertFalse(node.isCellField, "appearance: none is the author's box, not the cell's field")
        XCTAssertEqual(field.frame, node.contentBox())

        let area = NodeView(id: 2, kind: "textarea", presenter: session.presenter)
        area.bounds = CGRect(x: 0, y: 0, width: 338, height: 100)
        area.applyStyle([:])
        area.applyFieldContent(["rect": [0.0, 8.0, 338.0, 84.0], "cell": true])
        let view = try XCTUnwrap(area.textArea)
        XCTAssertEqual(view.layer.borderWidth, 0)
        XCTAssertEqual(view.layer.cornerRadius, 0)
        XCTAssertNil(view.layer.borderColor)
        XCTAssertEqual(view.textContainerInset, UIEdgeInsets(top: 8, left: 0, bottom: 8, right: 0))
        area.applyFieldContent(["rect": [12.0, 18.0, 312.0, 62.0]])
        XCTAssertEqual(view.layer.cornerRadius, FieldChromeCache.textareaRadius, "out of the row, the extended field look")
    }
    func testRegisteredFontIsThePreferredBodyFontAndChangesWithDynamicType() {
        let cache = FieldChromeCache()
        let engine = TextEngine.pair(resolve: { _ in nil })
        engine.fieldChrome = cache
        Owner.shared.sync { engine.measuring.fieldChrome = cache }
        cache.configure(.init(preferredContentSizeCategory: .large))
        let controlID: UInt16 = 9
        let first = Owner.shared.sync { TextEngine.controlText(engine.measuring.opaque, 0, controlID) }
        XCTAssertEqual(Owner.shared.sync { engine.measuring.platformControlID }, controlID)
        XCTAssertEqual(engine.platformControlID, controlID)
        let drawn = engine.font(size: CGFloat(first.size), weight: Int(first.weight), family: Int(controlID), italic: first.italic != 0)
        XCTAssertEqual(drawn, cache.body)
        XCTAssertEqual(drawn.fontName, cache.body.fontName)
        cache.configure(.init(preferredContentSizeCategory: .accessibilityExtraExtraExtraLarge))
        let large = Owner.shared.sync { TextEngine.controlText(engine.measuring.opaque, 0, controlID) }
        XCTAssertGreaterThan(large.size, first.size)
        XCTAssertEqual(engine.font(size: CGFloat(large.size), weight: Int(large.weight), family: Int(controlID), italic: false), cache.body)
    }
    func testD3MappingsAndPublishedEditorRectLeaveTheBareFieldAlone() throws {
        let session = ExactApp.shared.makeSession(label: "native-field-mappings")
        defer { session.destroy() }
        let presenter = session.presenter
        let field = NodeView(id: 1, kind: "input", presenter: presenter)
        field.bounds = CGRect(x: 0, y: 0, width: 240, height: 80)
        field.applyProps(set: ["value": "hello", "placeholder": "Placeholder", "disabled": "true", "type": "password"], clear: [])
        field.applyStyle(["font_size": .number(26), "font_style": .string("italic"), "text_align": .string("center"), "text_color": .array([.number(208), .number(32), .number(48), .number(255)]), "letter_spacing": .number(2), "accent_color": .array([.number(0), .number(180), .number(0), .number(255)])])
        field.applyFieldContent(["rect": [15.0, 10.0, 210.0, 60.0]])
        let native = try XCTUnwrap(field.field)
        XCTAssertEqual(native.text, "hello")
        XCTAssertEqual(native.borderStyle, .roundedRect)
        XCTAssertFalse(native.isEnabled)
        XCTAssertTrue(native.isSecureTextEntry)
        XCTAssertEqual(native.font?.pointSize, 26)
        XCTAssertTrue(native.font?.fontDescriptor.symbolicTraits.contains(.traitItalic) == true)
        XCTAssertEqual(native.textAlignment, .center)
        XCTAssertEqual(native.defaultTextAttributes[.kern] as? CGFloat, 2)
        XCTAssertEqual(native.frame, field.bounds)
        XCTAssertEqual(native.textRect(forBounds: native.bounds).minX, 15)
        XCTAssertEqual(native.textRect(forBounds: native.bounds).midY, 40)
        XCTAssertEqual(native.textRect(forBounds: CGRect(x: 0, y: 0, width: 100, height: 100)), CGRect(x: 15, y: 10, width: 70, height: 80), "UIKit's inset probe uses synthetic bounds")
        XCTAssertEqual(native.attributedPlaceholder?.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? UIColor, .placeholderText)
        field.showFocusRing(true)
        XCTAssertFalse(field.layer.sublayers?.contains { $0 is CAShapeLayer && ($0 as? CAShapeLayer)?.lineWidth == 3 } == true)
        field.applyStyle(["appearance": .string("none"), "padding_left": .number(10)])
        XCTAssertEqual(native.borderStyle, .none)
        XCTAssertEqual(native.frame, field.contentBox())
    }
    /// LLP 1115: a bare (`appearance="none"`) field's placeholder is UIKit's
    /// `placeholderText`, which follows Increase Contrast, while the field's
    /// `color` is not its own (§2, LLP 1115.000 D2): no row, or a colour its
    /// author did not write on it, as the one a grouped list's row gives its
    /// field. A colour written on the field is the ink its placeholder
    /// mutes, the platform's label colour and the row's own colour included.
    func testABareFieldsPlaceholderIsUIKitsUntilItsColourIsWritten() throws {
        let session = ExactApp.shared.makeSession(label: "bare-field-placeholder")
        defer { session.destroy() }
        let row = NodeView(id: 2, kind: "view", presenter: session.presenter)
        let field = NodeView(id: 1, kind: "input", presenter: session.presenter)
        field.bounds = CGRect(x: 0, y: 0, width: 240, height: 44)
        row.addSubview(field)
        field.applyProps(set: ["placeholder": "Name"], clear: [])
        let native = try XCTUnwrap(field.field)
        func ink() -> UIColor? { native.attributedPlaceholder?.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? UIColor }
        let wrote: BatchValue = .array([.string("text_color")])
        field.applyStyle(["appearance": .string("none")])
        XCTAssertEqual(native.borderStyle, .none)
        XCTAssertEqual(ink(), .placeholderText, "no colour row")
        let label: BatchValue = .object(["sys": .string("labelColor"), "c": .array([.array([.number(0), .number(0), .number(0), .number(255)]), .array([.number(255), .number(255), .number(255), .number(255)])])])
        field.applyStyle(["appearance": .string("none"), "text_color": label])
        XCTAssertEqual(ink(), .placeholderText, "the label colour it was given is not a `color` its author wrote")
        let rust: BatchValue = .array([.number(181), .number(86), .number(43), .number(255)])
        row.applyStyle(["text_color": rust, "written": wrote])
        field.applyStyle(["appearance": .string("none"), "text_color": rust])
        XCTAssertEqual(ink(), .placeholderText, "the row's colour, inherited, is not the field's own")
        func muted(_ want: [Double], _ why: String) throws {
            var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
            XCTAssertTrue(try XCTUnwrap(ink()).getRed(&r, green: &g, blue: &b, alpha: &a))
            for (got, want) in zip([r, g, b, a], want + [0.30]) { XCTAssertEqual(got, want, accuracy: 0.01, "\(why): \([r, g, b, a])") }
        }
        field.applyStyle(["appearance": .string("none"), "text_color": rust, "written": wrote])
        try muted([181.0 / 255, 86.0 / 255, 43.0 / 255], "the row's colour, written on the field too, is its own ink")
        field.applyStyle(["appearance": .string("none"), "text_color": .array([.number(43), .number(86), .number(181), .number(255)]), "written": wrote])
        try muted([43.0 / 255, 86.0 / 255, 181.0 / 255], "the field's own ink, muted")
        field.applyStyle(["appearance": .string("none"), "text_color": .array([.number(43), .number(86), .number(181), .number(255)])])
        XCTAssertEqual(ink(), .placeholderText, "the same colour from a sheet (no word that its author wrote it) is not")
    }
    /// LLP 1115 wave 2: an in-content search field is `UISearchTextField`'s
    /// look — its fill and magnifier behind the editing field, the text
    /// clear of the magnifier, the clear button while editing where UIKit's
    /// sits — and stops being one when its type or appearance changes.
    func testSearchFieldIsUIKitsSearchField() throws {
        let session = ExactApp.shared.makeSession(label: "native-search-field")
        defer { session.destroy() }
        let node = NodeView(id: 1, kind: "input", presenter: session.presenter)
        node.bounds = CGRect(x: 0, y: 0, width: 300, height: 36)
        node.applyProps(set: ["type": "search", "placeholder": "Search"], clear: [])
        node.applyStyle(["font_size": .number(17)])
        let probe = UISearchTextField(frame: node.bounds)
        probe.font = .preferredFont(forTextStyle: .body)
        probe.clearButtonMode = .always
        probe.text = "Hg"
        let content = probe.textRect(forBounds: node.bounds)
        XCTAssertGreaterThan(content.minX, 20, "UIKit's text clears its magnifier")
        node.applyFieldContent(["rect": [content.minX, content.minY, content.width, content.height].map(Double.init)])
        let field = try XCTUnwrap(node.field)
        let chrome = try XCTUnwrap(node.searchChrome)
        XCTAssertEqual(field.borderStyle, .none, "the search chrome draws the field, not a rounded rect")
        XCTAssertEqual(field.clearButtonMode, .whileEditing)
        XCTAssertEqual(chrome.frame, field.frame)
        XCTAssertFalse(chrome.isUserInteractionEnabled)
        XCTAssertTrue(chrome.accessibilityElementsHidden)
        XCTAssertNotNil(chrome.leftView, "the magnifier")
        XCTAssertEqual(node.subviews.firstIndex(of: chrome).map { $0 < node.subviews.firstIndex(of: field)! }, true, "behind the field")
        XCTAssertGreaterThan(field.textRect(forBounds: field.bounds).minX, chrome.leftViewRect(forBounds: field.bounds).maxX - 1, "the text clears the magnifier")
        XCTAssertEqual(field.clearButtonRect(forBounds: field.bounds), chrome.clearButtonRect(forBounds: field.bounds))
        XCTAssertLessThanOrEqual(field.textRect(forBounds: field.bounds).maxX, field.clearButtonRect(forBounds: field.bounds).minX + 1, "the text never runs under the clear button")
        node.applyProps(set: ["type": "text"], clear: [])
        XCTAssertNil(node.searchChrome)
        XCTAssertEqual(field.borderStyle, .roundedRect)
        XCTAssertEqual(field.clearButtonMode, .never)
        node.applyProps(set: ["type": "search"], clear: [])
        XCTAssertNotNil(node.searchChrome)
        node.applyStyle(["appearance": .string("none")])
        XCTAssertNil(node.searchChrome, "appearance: none is the author's field")
        XCTAssertEqual(field.clearButtonMode, .never)
    }
    func testNativeTextareaExtendsTheFieldLookAndHonoursContentRect() throws {
        let session = ExactApp.shared.makeSession(label: "native-textarea-mappings")
        defer { session.destroy() }
        let presenter = session.presenter
        let node = NodeView(id: 1, kind: "textarea", presenter: presenter)
        node.bounds = CGRect(x: 0, y: 0, width: 240, height: 100)
        node.applyStyle([:])
        node.applyFieldContent(["rect": [12.0, 18.0, 212.0, 62.0]])
        let view = try XCTUnwrap(node.textArea)
        XCTAssertEqual(view.layer.cornerRadius, FieldChromeCache.textareaRadius)
        XCTAssertEqual(view.textContainerInset, UIEdgeInsets(top: 18, left: 12, bottom: 20, right: 16))
        XCTAssertTrue(view.adjustsFontForContentSizeCategory)
        node.traitOverrides.userInterfaceStyle = .dark
        node.updateTraitsIfNeeded(); view.updateTraitsIfNeeded()
        XCTAssertEqual(view.layer.borderColor, UIColor.separator.resolvedColor(with: view.traitCollection).cgColor)
    }
    func testNativeFieldValuePaintsInsideThePublishedRect() throws {
        let session = ExactApp.shared.makeSession(label: "native-field-pixels")
        defer { session.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 150))
        window.overrideUserInterfaceStyle = .light
        window.backgroundColor = .white
        let node = NodeView(id: 1, kind: "input", presenter: session.presenter)
        node.frame = CGRect(x: 10, y: 10, width: 240, height: 34)
        window.addSubview(node)
        window.makeKeyAndVisible()
        node.applyProps(set: ["value": "Visible value"], clear: [])
        node.applyStyle(["font_size": .number(17), "text_color": .array([.number(0), .number(0), .number(0), .number(255)])])
        node.applyFieldContent(["rect": [7.0, 0.0, 226.0, 34.0]])
        window.layoutIfNeeded()
        CATransaction.flush()
        let image = UIGraphicsImageRenderer(bounds: node.bounds).image { ctx in
            UIColor.white.setFill(); ctx.fill(node.bounds)
            node.layer.render(in: ctx.cgContext)
        }
        let cg = try XCTUnwrap(image.cgImage)
        let bytes = CapturePixels.bytes(cg)
        let ink = stride(from: 0, to: bytes.count, by: 4).filter { CapturePixels.painted(bytes, at: $0) && bytes[$0] < 100 && bytes[$0 + 1] < 100 && bytes[$0 + 2] < 100 }.count
        XCTAssertGreaterThan(ink, 100, "native value draws; checking text alone misses a misplaced UIKit editor")
    }

    /// An unscrolled textarea whose authored padding leaves its content box
    /// shorter than a line draws its placeholder at the content box's first line,
    /// clipped by the view, as the web clips it; it drew a sliver. The box is
    /// the kernel's for `rows=1 padding-top=13` in a 34 pt row: UIKit's 8 pt
    /// inset and the padding above it, 5 pt of content. Its text starts where
    /// an unpadded textarea's does in its content box; the field's
    /// placeholder, beside it, shows too.
    func testAPaddedTextareasPlaceholderShowsAtItsFirstLineEvenInAShortBox() throws {
        let session = ExactApp.shared.makeSession(label: "padded-placeholder")
        defer { session.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 200))
        window.overrideUserInterfaceStyle = .light
        window.backgroundColor = .white
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        /// The placeholder's ink in a node's content: the rows and columns it covers, in points.
        func ink(_ kind: String, id: UInt32, height: CGFloat, rect: [Double]) throws -> (top: CGFloat, left: CGFloat, count: Int) {
            let node = NodeView(id: id, kind: kind, presenter: session.presenter)
            node.frame = CGRect(x: 10, y: 10, width: 240, height: height)
            window.addSubview(node)
            defer { node.removeFromSuperview() }
            node.applyProps(set: ["value": "", "placeholder": "Comment"], clear: [])
            node.applyStyle(["font_size": .number(17)])
            node.applyFieldContent(["rect": rect])
            window.layoutIfNeeded()
            if let area = node.textArea {
                area.layoutIfNeeded()
                area.contentOffset = .zero
                area.setNeedsDisplay()
                area.layer.displayIfNeeded()
            }
            CATransaction.flush()
            let format = UIGraphicsImageRendererFormat()
            format.scale = 2
            let image = UIGraphicsImageRenderer(bounds: node.bounds, format: format).image { ctx in
                UIColor.white.setFill(); ctx.fill(node.bounds)
                node.layer.render(in: ctx.cgContext)
            }
            let cg = try XCTUnwrap(image.cgImage)
            let bytes = try XCTUnwrap(cg.dataProvider?.data) as Data
            var top = CGFloat.infinity, left = CGFloat.infinity, count = 0
            // Inside the bezel's hairline and rounded corners.
            for y in 4..<(cg.height - 2) {
                for x in 12..<(cg.width - 12) {
                    let at = y * cg.bytesPerRow + x * 4
                    guard CapturePixels.painted(bytes, at: at), bytes[at] < 225, bytes[at + 1] < 225, bytes[at + 2] < 225 else { continue }
                    count += 1; top = min(top, CGFloat(y) / 2); left = min(left, CGFloat(x) / 2)
                }
            }
            return (top, left, count)
        }
        let short = try ink("textarea", id: 1, height: 34, rect: [5, 21, 230, 5])
        let plain = try ink("textarea", id: 2, height: 38, rect: [5, 8, 230, 22])
        let field = try ink("input", id: 3, height: 34, rect: [7, 13, 226, 21])
        XCTAssertGreaterThan(plain.count, 40, "an unpadded textarea's shows")
        XCTAssertGreaterThan(short.count, plain.count / 3, "the short box's shows, clipped (13 of its 20 pt line)")
        XCTAssertGreaterThan(field.count, 40, "the field's shows")
        XCTAssertGreaterThanOrEqual(short.top, 21, "below the authored padding")
        XCTAssertGreaterThanOrEqual(plain.top, 8, "below UIKit's inset")
        XCTAssertEqual(short.top - 21, plain.top - 8, accuracy: 1, "at the first line's place in each content box")
        XCTAssertEqual(short.left, plain.left, accuracy: 0.5, "at the same inline start")
    }

    func testAScrolledPaddedTextareasPlaceholderStaysOnItsFirstTypedLine() throws {
        let session = ExactApp.shared.makeSession(label: "scrolled-placeholder")
        defer { session.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 200))
        window.overrideUserInterfaceStyle = .light
        window.backgroundColor = .white
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        for (direction, value) in [("ltr", "Comment"), ("rtl", "שלום")] {
            let node = NodeView(id: 1, kind: "textarea", presenter: session.presenter)
            node.frame = CGRect(x: 10, y: 10, width: 240, height: 160)
            window.addSubview(node)
            defer { node.removeFromSuperview() }
            let black: BatchValue = .array([.number(0), .number(0), .number(0), .number(255)])
            node.applyProps(set: ["value": "", "placeholder": value], clear: [])
            node.applyStyle(["font_size": .number(17), "direction": .string(direction),
                             "text_color": black, "placeholder_color": black])
            node.applyFieldContent(["rect": [24.0, 64.0, 184.0, 0.0]])
            let area = try XCTUnwrap(node.textArea)
            func ink() throws -> CGRect {
                area.layer.displayIfNeeded()
                CATransaction.flush()
                let format = UIGraphicsImageRendererFormat()
                format.scale = 2
                let image = UIGraphicsImageRenderer(bounds: node.bounds, format: format).image { ctx in
                    UIColor.white.setFill(); ctx.fill(node.bounds)
                    node.layer.render(in: ctx.cgContext)
                }
                let cg = try XCTUnwrap(image.cgImage), bytes = CapturePixels.bytes(cg)
                var bounds = CGRect.null
                for y in 8..<(cg.height - 8) {
                    for x in 8..<(cg.width - 8) {
                        let at = (y * cg.width + x) * 4
                        if CapturePixels.painted(bytes, at: at), bytes[at] < 100, bytes[at + 1] < 100, bytes[at + 2] < 100 {
                            bounds = bounds.union(CGRect(x: CGFloat(x) / 2, y: CGFloat(y) / 2, width: 0.5, height: 0.5))
                        }
                    }
                }
                XCTAssertFalse(bounds.isNull, "\(direction): \(area.text.isEmpty ? "placeholder" : "typed text") draws")
                return bounds
            }
            let offsets = [CGPoint.zero, CGPoint(x: 0, y: 24), CGPoint.zero]
            var placeholders: [CGRect] = []
            for text in ["", value] {
                node.applyProps(set: ["value": text], clear: [])
                window.layoutIfNeeded()
                area.layoutIfNeeded()
                for (index, offset) in offsets.enumerated() {
                    area.contentOffset = offset
                    let bounds = try ink()
                    XCTAssertEqual(area.contentOffset, offset, "\(direction): capture at the requested scroll offset")
                    if text.isEmpty {
                        placeholders.append(bounds)
                    } else {
                        let placeholder = placeholders[index]
                        XCTAssertEqual(placeholder.minY, bounds.minY, accuracy: 0.5, "\(direction), \(offset): the same first line")
                        XCTAssertEqual(placeholder.minX, bounds.minX, accuracy: 0.5, "\(direction), \(offset): the same inline start")
                        XCTAssertEqual(placeholder.maxX, bounds.maxX, accuracy: 0.5, "\(direction), \(offset): the same available width")
                    }
                }
            }
            XCTAssertEqual(placeholders[1].minY, placeholders[0].minY - 24, accuracy: 0.5, "\(direction): scrolling moves the painted placeholder")
            XCTAssertEqual(placeholders[2], placeholders[0], "\(direction): scrolling back restores its position")
        }
    }

    /// LLP 1104 D3: an authored `::placeholder` colour is the placeholder's
    /// ink, its own alpha kept, on a field and a textarea; without the row
    /// each keeps UIKit's `placeholderText`.
    func testAnAuthoredPlaceholderColourIsThePlaceholdersInk() throws {
        let session = ExactApp.shared.makeSession(label: "authored-placeholder")
        defer { session.destroy() }
        let green: BatchValue = .array([.number(0), .number(128), .number(0), .number(128)])
        func isGreen(_ color: UIColor?, _ why: String) throws {
            var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
            XCTAssertTrue(try XCTUnwrap(color, why).getRed(&r, green: &g, blue: &b, alpha: &a))
            for (got, want) in zip([r, g, b, a], [0, 128.0 / 255, 0, 128.0 / 255]) { XCTAssertEqual(got, want, accuracy: 0.01, why) }
        }
        let node = NodeView(id: 1, kind: "input", presenter: session.presenter)
        node.bounds = CGRect(x: 0, y: 0, width: 240, height: 44)
        node.applyProps(set: ["placeholder": "Search"], clear: [])
        let native = try XCTUnwrap(node.field)
        func ink() -> UIColor? { native.attributedPlaceholder?.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? UIColor }
        XCTAssertEqual(ink(), .placeholderText)
        node.applyStyle(["placeholder_color": green])
        try isGreen(ink(), "a native field")
        node.applyProps(set: ["disabled": "true"], clear: [])
        try isGreen(ink(), "a disabled native field")
        node.applyStyle(["appearance": .string("none"), "placeholder_color": green])
        try isGreen(ink(), "a bare field")
        node.applyStyle([:])
        XCTAssertEqual(ink(), .placeholderText, "no row: UIKit's again")
        let area = NodeView(id: 2, kind: "textarea", presenter: session.presenter)
        area.frame = CGRect(x: 0, y: 0, width: 300, height: 88)
        area.applyProps(set: ["value": "", "placeholder": "Notes"], clear: [])
        let text = try XCTUnwrap(area.textArea as? TextArea)
        area.applyStyle(["placeholder_color": green])
        try isGreen(text.placeholderColor, "a textarea")
        area.applyStyle([:])
        XCTAssertNil(text.placeholderColor, "no row: UIKit's again")
    }

    /// #2301: `writingsuggestions="false"` turns off Writing Tools and inline
    /// predictions on `input` and `textarea`; clearing it restores `.default`.
    func testWritingSuggestionsFalseDisablesWritingToolsAndInlinePrediction() throws {
        let session = ExactApp.shared.makeSession(label: "writing-suggestions")
        defer { session.destroy() }
        let input = NodeView(id: 1, kind: "input", presenter: session.presenter)
        input.applyProps(set: ["writingSuggestions": "false"], clear: [])
        let field = try XCTUnwrap(input.field)
        XCTAssertEqual(field.inlinePredictionType, .no)
        if #available(iOS 18.0, *) { XCTAssertEqual(field.writingToolsBehavior, .none) }
        input.applyProps(set: [:], clear: ["writingSuggestions"])
        XCTAssertEqual(field.inlinePredictionType, .default)
        if #available(iOS 18.0, *) { XCTAssertEqual(field.writingToolsBehavior, .default) }

        let area = NodeView(id: 2, kind: "textarea", presenter: session.presenter)
        area.applyProps(set: ["writingSuggestions": "false"], clear: [])
        let tv = try XCTUnwrap(area.textArea)
        XCTAssertEqual(tv.inlinePredictionType, .no)
        if #available(iOS 18.0, *) { XCTAssertEqual(tv.writingToolsBehavior, .none) }
        area.applyProps(set: [:], clear: ["writingSuggestions"])
        XCTAssertEqual(tv.inlinePredictionType, .default)
        if #available(iOS 18.0, *) { XCTAssertEqual(tv.writingToolsBehavior, .default) }
    }

    /// An authored `:focus-visible` `outline-offset` rings an `appearance: none` input while its
    /// editor holds the focus, as an authored solid outline does: the view itself is not focused.
    func testAnAuthoredOutlineOffsetRingsAnInputWhoseEditorHasTheFocus() throws {
        let session = ExactApp.shared.makeSession(label: "field-offset-ring")
        defer { session.destroy() }
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "input", "style": ["appearance": "none", "outline_offset": 4.0]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 40],
        ]))
        let node = try XCTUnwrap(p.views[1])
        XCTAssertFalse(node.isNativeTextControl)
        node.updateFocusRing()
        XCTAssertNil(node.focusRing)
        node.pressPaint.focusShown = true
        node.updateFocusRing()
        XCTAssertNotNil(node.focusRing, "the editor's focus shows the authored ring")
    }

    /// An input's own line (`FieldLinesView`) is drawn again when what it lines changes at the same
    /// bounds: its value, its type, and its editing beginning and ending.
    func testAnInputsDrawnLineIsRedrawnWhenWhatItLinesChanges() throws {
        let session = ExactApp.shared.makeSession(label: "field-lines-redraw")
        defer { session.destroy() }
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "input", "props": ["value": "Docs"],
             "style": ["text_decoration_line": "underline", "text_decoration_style": "wavy"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 40],
        ]))
        let node = try XCTUnwrap(p.views[1]), field = try XCTUnwrap(node.field as? TextField)
        node.layoutIfNeeded(); field.layoutIfNeeded()
        let lines = try XCTUnwrap(field.subviews.lazy.compactMap { $0 as? FieldLinesView }.first)
        XCTAssertFalse(lines.bounds.isEmpty)
        func redrawn(_ change: () -> Void) -> Bool {
            lines.layer.displayIfNeeded()
            XCTAssertFalse(lines.layer.needsDisplay(), "drawn before the change")
            change()
            return lines.layer.needsDisplay()
        }
        XCTAssertTrue(redrawn { p.apply(wireBatch([["op": "props", "id": 1, "set": ["value": "Documentation"], "clear": []]])) }, "value")
        XCTAssertTrue(redrawn { p.apply(wireBatch([["op": "props", "id": 1, "set": ["type": "password"], "clear": []]])) }, "type")
        let delegate = try XCTUnwrap(field.delegate)
        XCTAssertTrue(redrawn { delegate.textFieldDidBeginEditing?(field) }, "editing")
        XCTAssertTrue(redrawn { delegate.textFieldDidEndEditing?(field) }, "done editing")
    }

    /// `FieldLinesView` clips horizontally to the text rect (keeping search icons and steppers clear)
    /// while letting thick/wavy underlines extend vertically into the field's vertical padding.
    func testAnInputsThickWavyUnderlineReachesIntoVerticalPadding() throws {
        let session = ExactApp.shared.makeSession(label: "field-lines-vertical-clip")
        defer { session.destroy() }
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "input", "props": ["value": "Documentation overflowing past the text rect"],
             "style": ["font_size": 17.0, "text_decoration_line": "underline", "text_decoration_style": "wavy",
                       "text_decoration_thickness": 4.0, "text_decoration_color": [255.0, 0, 0, 255]]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 44],
        ]))
        let node = try XCTUnwrap(p.views[1]), field = try XCTUnwrap(node.field as? TextField)
        node.applyKernelContentBox(CGRect(x: 12, y: 12, width: 176, height: 20), padding: [12, 12, 12, 12])
        node.layoutIfNeeded(); field.layoutIfNeeded()
        let lines = try XCTUnwrap(field.subviews.lazy.compactMap { $0 as? FieldLinesView }.first)
        let box = field.textRect(forBounds: field.bounds)
        let format = UIGraphicsImageRendererFormat(); format.scale = 1
        let image = UIGraphicsImageRenderer(bounds: lines.bounds, format: format).image { _ in lines.draw(lines.bounds) }
        let cg = try XCTUnwrap(image.cgImage)
        let (width, height) = (cg.width, cg.height)
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        let ctx = try XCTUnwrap(CGContext(data: &bytes, width: width, height: height, bitsPerComponent: 8,
                                          bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.draw(cg, in: CGRect(x: 0, y: 0, width: width, height: height))
        var belowTextRect = 0, outsideHorizontal = 0
        for y in 0..<height {
            for x in 0..<width {
                let i = (y * width + x) * 4
                if bytes[i] > 200 && bytes[i + 1] < 40 && bytes[i + 2] < 40 && bytes[i + 3] > 128 {
                    if CGFloat(y) >= box.maxY { belowTextRect += 1 }
                    if CGFloat(x) < box.minX || CGFloat(x) >= box.maxX { outsideHorizontal += 1 }
                }
            }
        }
        XCTAssertGreaterThan(belowTextRect, 0, "wavy 4px underline must paint into vertical padding below textRect (\(box.maxY))")
        XCTAssertEqual(outsideHorizontal, 0, "horizontal clip keeps icons and steppers clear")
    }

    /// A pressable with `backgroundMaterial` (`glass`, `glass-clear`, or blur), `overflow="hidden"`,
    /// and `:focus-visible outline` keeps children hosted in `materialView.contentView` (no empty
    /// `clipBox`), puts the overflow clip, corner radius and shaped mask on `contentView`, and keeps
    /// `node.clipsToBounds == false` so the outward `focusRing` on `node.layer` stays unclipped.
    func testAMaterialPressableWithOverflowHiddenKeepsAuthoredFocusOutlineUnclipped() throws {
        let session = ExactApp.shared.makeSession(label: "material-focus-clip-ios")
        defer { session.destroy() }
        let p = session.presenter
        for (idx, materialKind) in ["glass", "glass-clear", "ultra-thin"].enumerated() {
            let rootId = UInt32(idx * 10 + 1)
            let nodeId = UInt32(idx * 10 + 2)
            let childId = UInt32(idx * 10 + 3)
            let focusedOutline: [String: Any] = [
                "overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 10.0,
                "outline_style": "solid", "outline_width": 2.0, "outline_offset": 4.0,
                "outline_color": [255.0, 0, 0, 255],
                "looks": ["focus_visible": [
                    "outline_style": "solid", "outline_width": 2.0, "outline_offset": 4.0,
                    "outline_color": [255.0, 0, 0, 255],
                ]],
            ]
            p.apply(wireBatch([
                ["op": "create", "id": rootId, "kind": "view"],
                ["op": "create", "id": nodeId, "kind": "view",
                 "props": ["backgroundMaterial": materialKind], "handlers": ["press"],
                 "style": focusedOutline],
                ["op": "create", "id": childId, "kind": "view",
                 "props": ["testId": "child-\(idx)"],
                 "style": ["background_color": [0.0, 0, 255, 255]]],
                ["op": "children", "id": nodeId, "ids": [childId]],
                ["op": "children", "id": rootId, "ids": [nodeId]],
                ["op": "roots", "ids": [rootId]],
                ["op": "frame", "id": rootId, "x": 0, "y": 0, "w": 240, "h": 120],
                ["op": "frame", "id": nodeId, "x": 20, "y": 20, "w": 120, "h": 40],
                ["op": "frame", "id": childId, "x": -10, "y": -10, "w": 140, "h": 60],
            ]))
            let node = try XCTUnwrap(p.views[nodeId])
            let child = try XCTUnwrap(p.views[childId])
            let material = try XCTUnwrap(node.materialView)
            node.layoutIfNeeded()
            node.layer.displayIfNeeded()
            XCTAssertTrue(child.isDescendant(of: material.contentView), "\(materialKind): keeps native material hosting")
            XCTAssertNil(node.clipBox, "\(materialKind): must not create an empty ClipBox")
            XCTAssertTrue(node.materialClipsContent, "\(materialKind): materialContent carries overflow clip")
            XCTAssertFalse(node.clipsToBounds, "\(materialKind): node layer stays unclipped for focusRing")
            XCTAssertTrue(material.contentView.clipsToBounds, "\(materialKind): contentView clips children")
            XCTAssertEqual(material.contentView.layer.cornerRadius, 10, accuracy: 0.001, "\(materialKind): contentView radius")
            node.focusVisible = true
            node.updateFocusRing()
            let ring = try XCTUnwrap(node.focusRing, "\(materialKind): focusRing installed on node.layer")
            XCTAssertTrue(ring.superlayer === node.layer)
            let ringBox = try XCTUnwrap(ring.path?.boundingBoxOfPath)
            XCTAssertLessThan(ringBox.minX, 0, "\(materialKind): ring extends past left edge")
            XCTAssertGreaterThan(ringBox.maxX, node.bounds.maxX, "\(materialKind): ring extends past right edge")

            // A shaped corner mask lands on `material.contentView.layer.mask`, never on `node.layer.mask`.
            var beveled = focusedOutline
            beveled["corner_shape"] = [0.0, 0.0, 0.0, 0.0]
            p.apply(wireBatch([["op": "style", "id": nodeId, "style": beveled]]))
            node.layoutIfNeeded()
            node.layer.displayIfNeeded()
            XCTAssertNotNil(material.contentView.layer.mask, "\(materialKind): shaped clip mask on contentView")
            XCTAssertNil(node.layer.mask, "\(materialKind): node layer stays unmasked so focusRing shows")

            // Removing the focus outline returns the clip to the node itself and clears contentView's clip.
            p.apply(wireBatch([["op": "style", "id": nodeId, "style": ["overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 10.0]]]))
            node.layoutIfNeeded()
            node.layer.displayIfNeeded()
            XCTAssertFalse(node.materialClipsContent, "\(materialKind): restores self clip")
            XCTAssertTrue(node.clipsToBounds, "\(materialKind): node clips itself again")
            XCTAssertFalse(material.contentView.clipsToBounds, "\(materialKind): contentView clip cleared")
            XCTAssertEqual(material.contentView.layer.cornerRadius, 0, accuracy: 0.001)
            XCTAssertNil(material.contentView.layer.mask)
        }
    }

    /// A Markdown `textarea` (`markup="markdown"`) draws field `:hover` decorations (both wavy/thick
    /// and plain solid underlines) over its laid-out text without overwriting Markdown storage attributes.
    func testAMarkdownEditorDrawsHoverFieldDecorationsWhilePreservingFormatting() throws {
        ExactMarkdown.install()
        let session = ExactApp.shared.makeSession(label: "markdown-field-lines-ios")
        defer { session.destroy() }
        let p = session.presenter
        let hoverWavy: [String: Any] = [
            "text_decoration_line": "underline", "text_decoration_style": "wavy",
            "text_decoration_thickness": 3.0, "text_decoration_color": [255.0, 0, 0, 255],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "textarea",
             "props": ["value": "**Docs**", "markup": "markdown"],
             "style": ["font_size": 20.0, "looks": ["hover": hoverWavy]]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 160],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 280, "h": 100],
        ]))
        let node = try XCTUnwrap(p.views[2]), field = try XCTUnwrap(node.textArea as? TextArea)
        XCTAssertNotNil(field.markup, "Markdown editor installed")
        node.layoutIfNeeded(); field.layoutIfNeeded()
        func redPixels() throws -> Int {
            let format = UIGraphicsImageRendererFormat(); format.scale = 1
            let image = UIGraphicsImageRenderer(bounds: field.bounds, format: format).image { _ in field.draw(field.bounds) }
            let cg = try XCTUnwrap(image.cgImage)
            let (w, h) = (cg.width, cg.height)
            var bytes = [UInt8](repeating: 0, count: w * h * 4)
            let ctx = try XCTUnwrap(CGContext(data: &bytes, width: w, height: h, bitsPerComponent: 8,
                                              bytesPerRow: w * 4, space: CGColorSpaceCreateDeviceRGB(),
                                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
            var count = 0
            for i in stride(from: 0, to: bytes.count, by: 4) {
                if bytes[i] > 200 && bytes[i + 1] < 40 && bytes[i + 2] < 40 && bytes[i + 3] > 128 { count += 1 }
            }
            return count
        }
        XCTAssertEqual(try redPixels(), 0, "no decoration before hover")
        node.lookState(hovered: true)
        XCTAssertTrue(node.drawsFieldLines)
        XCTAssertGreaterThan(try redPixels(), 0, "wavy hover underline draws over Markdown editor text")
        let boldFont = try XCTUnwrap(field.textStorage.attribute(.font, at: 2, effectiveRange: nil) as? UIFont)
        XCTAssertTrue(boldFont.fontDescriptor.symbolicTraits.contains(.traitBold), "Markdown bold attribute preserved")
        XCTAssertNil(field.textStorage.attribute(.underlineStyle, at: 2, effectiveRange: nil), "storage not overwritten")
        // Plain solid auto-thickness underline also draws over the Markdown editor without clobbering storage.
        let hoverSolid: [String: Any] = [
            "text_decoration_line": "underline", "text_decoration_style": "solid",
            "text_decoration_thickness": "auto", "text_decoration_color": [255.0, 0, 0, 255],
        ]
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["font_size": 20.0, "looks": ["hover": hoverSolid]]]]))
        XCTAssertTrue(node.drawsFieldLines)
        XCTAssertGreaterThan(try redPixels(), 0, "solid hover underline draws over Markdown editor text")
        XCTAssertNil(field.textStorage.attribute(.underlineStyle, at: 2, effectiveRange: nil))
        node.lookState(hovered: false)
        XCTAssertFalse(node.drawsFieldLines)
        XCTAssertEqual(try redPixels(), 0, "leaving hover clears drawn line")
    }

    /// Plain `textarea` reconciles native `text-decoration` attributes in `textViewDidChange(_:)`
    /// so undo/redo or paste never leaves missing or stale underline attributes in `textStorage`.
    func testPlainTextAreaReconcilesDecorationOnTextViewDidChange() throws {
        let session = ExactApp.shared.makeSession(label: "textarea-deco-sync-ios")
        defer { session.destroy() }
        let p = session.presenter
        let hoverUnderline: [String: Any] = ["text_decoration_line": "underline", "text_decoration_style": "solid"]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "textarea", "props": ["value": "Docs"],
             "style": ["font_size": 16.0, "looks": ["hover": hoverUnderline]]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 160],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 280, "h": 100],
        ]))
        let node = try XCTUnwrap(p.views[2]), field = try XCTUnwrap(node.textArea as? TextArea)
        let full = NSRange(location: 0, length: field.textStorage.length)
        node.lookState(hovered: true)
        XCTAssertEqual(field.textStorage.attribute(.underlineStyle, at: 0, effectiveRange: nil) as? Int, NSUnderlineStyle.single.rawValue)
        field.textStorage.removeAttribute(.underlineStyle, range: full)
        node.textViewDidChange(field)
        XCTAssertEqual(field.textStorage.attribute(.underlineStyle, at: 0, effectiveRange: nil) as? Int, NSUnderlineStyle.single.rawValue,
                       "textViewDidChange() must restore active hover underline if undo/paste drops it")
        node.lookState(hovered: false)
        field.textStorage.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue, range: full)
        node.textViewDidChange(field)
        XCTAssertNil(field.textStorage.attribute(.underlineStyle, at: 0, effectiveRange: nil),
                     "textViewDidChange() must strip stale underline restored by undo after leaving hover")
    }

    /// A read-only `textarea` (`editable="false"`) omits UIKit's `textViewDidBeginEditing` /
    /// `textViewDidEndEditing` callbacks; becoming and resigning first responder must still
    /// activate and clear its `:focus-visible` authored focus ring.
    func testReadOnlyTextAreaDrawsAndClearsAuthoredFocusRingOnFocusAndBlur() throws {
        let session = ExactApp.shared.makeSession(label: "readonly-textarea-ring-ios")
        defer { session.destroy() }
        let p = session.presenter
        let style: [String: Any] = [
            "looks": ["focus_visible": [
                "outline_style": "solid", "outline_width": 4.0,
                "outline_color": [255.0, 0.0, 0.0, 255.0],
            ]],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "textarea", "props": ["value": "Read only", "editable": "false"], "style": style],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 160.0],
            ["op": "frame", "id": 2, "x": 20.0, "y": 20.0, "w": 240.0, "h": 80.0],
        ]))
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 160))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true; p.viewport.removeFromSuperview() }
        let node = try XCTUnwrap(p.views[2]), area = try XCTUnwrap(node.textArea)
        XCTAssertFalse(area.isEditable)
        XCTAssertNil(node.focusRing)

        XCTAssertTrue(area.becomeFirstResponder())
        XCTAssertTrue(node.pressPaint.focusShown, "read-only textarea activates :focus-visible look on focus")
        let ring = try XCTUnwrap(node.focusRing, "read-only textarea draws authored focus ring")
        XCTAssertEqual(ring.lineWidth, 4.0, accuracy: 0.01)

        XCTAssertTrue(area.resignFirstResponder())
        XCTAssertFalse(node.pressPaint.focusShown, "read-only textarea clears :focus-visible look on blur")
        XCTAssertNil(node.focusRing, "read-only textarea removes authored focus ring on blur")
    }

    /// Hovering an ancestor with `:hover text-decoration="underline red 3px"` carries the underline
    /// into an in-flow `input`, preserves a stroke the field adds, and stops at an out-of-flow `input`.
    func testParentHoverUnderlineReachesInFlowFieldAndPreservesOwnStroke() throws {
        let session = ExactApp.shared.makeSession(label: "field-ancestor-deco-ios")
        defer { session.destroy() }
        let p = session.presenter
        let parentHover: [String: Any] = [
            "text_decoration_line": "underline", "text_decoration_style": "solid",
            "text_decoration_thickness": 3.0, "text_decoration_color": [255.0, 0.0, 0.0, 255.0],
        ]
        let childHover: [String: Any] = [
            "text_decoration_line": "line-through", "text_decoration_style": "solid",
            "text_decoration_color": [0.0, 0.0, 255.0, 255.0],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["looks": ["hover": parentHover]]],
            ["op": "create", "id": 2, "kind": "input", "props": ["value": "Docs"],
             "style": ["appearance": "none", "font_size": 20.0, "looks": ["hover": childHover]]],
            ["op": "create", "id": 3, "kind": "input", "props": ["value": "Float"],
             "style": ["appearance": "none", "position_type": "absolute", "font_size": 20.0]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 140.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 240.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 10.0, "y": 70.0, "w": 240.0, "h": 40.0],
        ]))
        let parent = try XCTUnwrap(p.views[1])
        let inflow = try XCTUnwrap(p.views[2]), inflowField = try XCTUnwrap(inflow.field)
        let floating = try XCTUnwrap(p.views[3])

        parent.lookState(hovered: true)
        XCTAssertNotNil(inflow.fieldDrawnLines(currentColor: inflow.fieldInk)?.underline)
        XCTAssertNotNil(inflowField.subviews.first { $0 is FieldLinesView })
        XCTAssertFalse(floating.drawsFieldLines)

        inflow.lookState(hovered: true)
        XCTAssertNotNil(inflow.fieldDrawnLines(currentColor: inflow.fieldInk)?.underline)
        XCTAssertEqual(inflowField.defaultTextAttributes[.strikethroughStyle] as? Int, NSUnderlineStyle.single.rawValue)

        inflow.lookState(hovered: false)
        parent.lookState(hovered: false)
        XCTAssertFalse(inflow.drawsFieldLines)
        XCTAssertNil(inflowField.subviews.first { $0 is FieldLinesView })
    }

    /// A wrapper moved out of a parent whose underline reached its input takes the line off the input.
    func testAWrapperLeavingADecoratedParentTakesItsInputsLineOff() throws {
        let session = ExactApp.shared.makeSession(label: "field-deco-move-ios")
        defer { session.destroy() }
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["text_decoration_line": "underline"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "create", "id": 5, "kind": "input", "props": ["value": "Docs"], "style": ["appearance": "none"]],
            ["op": "children", "id": 4, "ids": [5]], ["op": "children", "id": 2, "ids": [4]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 140.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 60.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 70.0, "w": 300.0, "h": 60.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 300.0, "h": 60.0],
            ["op": "frame", "id": 5, "x": 10.0, "y": 10.0, "w": 240.0, "h": 40.0],
        ]))
        let field = try XCTUnwrap(p.views[5]?.field)
        XCTAssertEqual(field.defaultTextAttributes[.underlineStyle] as? Int, NSUnderlineStyle.single.rawValue)
        p.apply(wireBatch([["op": "children", "id": 2, "ids": []], ["op": "children", "id": 3, "ids": [4]]]))
        XCTAssertEqual(field.defaultTextAttributes[.underlineStyle] as? Int ?? 0, 0)
    }

    /// An input's `text-underline-offset` moves its underline. `NSUnderlineStyle` has no offset, so
    /// the field draws the line, its top the offset below the baseline (CSS Text Decoration 4 §2.5).
    func testAnInputsUnderlineOffsetIsDrawnByTheField() throws {
        let session = ExactApp.shared.makeSession(label: "field-deco-offset-ios")
        defer { session.destroy() }
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "input", "props": ["value": "Docs"],
             "style": ["appearance": "none", "font_size": 20.0, "text_decoration_line": "underline", "text_underline_offset": 8.0]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 60.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 240.0, "h": 40.0],
        ]))
        let node = try XCTUnwrap(p.views[2]), field = try XCTUnwrap(node.field)
        XCTAssertEqual(field.defaultTextAttributes[.underlineStyle] as? Int ?? 0, 0)
        XCTAssertNotNil(field.subviews.first { $0 is FieldLinesView })
        let lines = try XCTUnwrap(node.fieldDrawnLines(currentColor: node.fieldInk))
        XCTAssertEqual(lines.underlineOffset, .fixed(px: 8, pct: 0))
        let reach = try XCTUnwrap(lines.verticalReach(font: try XCTUnwrap(field.font)))
        XCTAssertEqual(reach.minY, 8, accuracy: 0.001)
    }

    /// The field's own `currentcolor` line is its ink, unresolved, so a dynamic colour follows the
    /// traits it is drawn in; an ancestor's line with no colour above it is `CanvasText`, not the
    /// field's ink.
    func testAFieldsOwnCurrentColorLineStaysDynamicAndAnAncestorsIsCanvasText() throws {
        let session = ExactApp.shared.makeSession(label: "field-deco-color-ios")
        defer { session.destroy() }
        let p = session.presenter
        p.apply(wireBatch([
            // Light whatever the simulator's appearance, so the root's `CanvasText` is black.
            ["op": "create", "id": 1, "kind": "view", "style": ["color_scheme": "light", "text_decoration_line": "line-through"]],
            ["op": "create", "id": 2, "kind": "input", "props": ["value": "Docs"],
             "style": ["appearance": "none", "text_decoration_line": "underline"]],
            ["op": "create", "id": 3, "kind": "input", "props": ["value": "Docs"],
             "style": ["appearance": "none", "text_color": [255.0, 0.0, 0.0, 255.0]]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 140.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 240.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 10.0, "y": 70.0, "w": 240.0, "h": 40.0],
        ]))
        let own = try XCTUnwrap(p.views[2]?.field), red = try XCTUnwrap(p.views[3]?.field)
        XCTAssertEqual(own.defaultTextAttributes[.underlineColor] as? UIColor, SystemColor.canvasText,
                       "the field's own ink, the dynamic colour itself")
        let struck = try XCTUnwrap(red.defaultTextAttributes[.strikethroughColor] as? UIColor)
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        struck.resolvedColor(with: UITraitCollection(userInterfaceStyle: .light)).getRed(&r, green: &g, blue: &b, alpha: &a)
        XCTAssertLessThan(r, 0.5, "the root's CanvasText, not the field's red")
    }

    /// A field keeps its ancestors' line colours resolved: they resolve again when the decorating
    /// box's scheme changes, though the field keeps its own, and when the accent above it changes.
    func testAnAncestorsLineTakesItsColourAgainWhenItsSchemeOrAccentChanges() throws {
        let session = ExactApp.shared.makeSession(label: "field-deco-recolor-ios")
        defer { session.destroy() }
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 140))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.isHidden = false
        defer { window.isHidden = true; p.viewport.removeFromSuperview() }
        let tint: [String: Any] = ["sys": "@tint", "c": [[0, 122, 255, 255], [10, 132, 255, 255]]]
        let red: [Any] = [255.0, 0.0, 0.0, 255.0], blue: [Any] = [0.0, 0.0, 255.0, 255.0]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["color_scheme": "light", "text_decoration_line": "underline"]],
            ["op": "create", "id": 3, "kind": "view", "style": ["color_scheme": "light"]],
            ["op": "create", "id": 4, "kind": "input", "props": ["value": "Docs"], "style": ["appearance": "none", "text_color": red]],
            ["op": "create", "id": 5, "kind": "view", "style": ["accent_color": red]],
            ["op": "create", "id": 6, "kind": "view", "style": ["text_decoration_line": "underline", "text_decoration_color": tint]],
            ["op": "create", "id": 7, "kind": "input", "props": ["value": "Docs"], "style": ["appearance": "none"]],
            ["op": "children", "id": 3, "ids": [4]], ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 6, "ids": [7]], ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 1, "ids": [2, 5]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 140.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 60.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 300.0, "h": 60.0],
            ["op": "frame", "id": 4, "x": 10.0, "y": 10.0, "w": 240.0, "h": 40.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 70.0, "w": 300.0, "h": 60.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 300.0, "h": 60.0],
            ["op": "frame", "id": 7, "x": 10.0, "y": 10.0, "w": 240.0, "h": 40.0],
        ]))
        let pinned = try XCTUnwrap(p.views[4]?.field), accented = try XCTUnwrap(p.views[7]?.field)
        /// Whether `field`'s underline is `rgb`, each channel 0 to 1, resolved in the field's own traits.
        func underlined(_ field: UITextField, _ rgb: [CGFloat]) -> Bool {
            guard let color = field.defaultTextAttributes[.underlineColor] as? UIColor else { return false }
            var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
            guard color.resolvedColor(with: field.traitCollection).getRed(&r, green: &g, blue: &b, alpha: &a) else { return false }
            return zip([r, g, b], rgb).allSatisfy { abs($0 - $1) < 0.02 }
        }
        XCTAssertTrue(underlined(pinned, [0, 0, 0]), "a light box's CanvasText")
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["color_scheme": "dark", "text_decoration_line": "underline"]]]))
        XCTAssertEqual(pinned.traitCollection.userInterfaceStyle, .light, "the field keeps its light scheme")
        waitFor("the line in the dark box's CanvasText") { underlined(pinned, [1, 1, 1]) }

        XCTAssertTrue(underlined(accented, [1, 0, 0]), "the accent above the box")
        p.apply(wireBatch([["op": "style", "id": 5, "style": ["accent_color": blue]]]))
        waitFor("the line in the new accent") { underlined(accented, [0, 0, 1]) }
    }

    /// A focus ring keeps a resolved colour, so one in the tint (an offset platform ring, an
    /// `AccentColor` outline) takes a new accent above it (`tintColorDidChange`).
    func testAFocusRingInTheTintTakesANewAccent() throws {
        let session = ExactApp.shared.makeSession(label: "focus-ring-accent-ios")
        defer { session.destroy() }
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 140))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.isHidden = false
        defer { window.isHidden = true; p.viewport.removeFromSuperview() }
        let tint: [String: Any] = ["sys": "@tint", "c": [[0, 122, 255, 255], [10, 132, 255, 255]]]
        let red: [Any] = [255.0, 0.0, 0.0, 255.0], blue: [Any] = [0.0, 0.0, 255.0, 255.0]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["accent_color": red]],
            ["op": "create", "id": 2, "kind": "view", "style": ["outline_offset": 4.0]],
            ["op": "create", "id": 3, "kind": "view", "style": [
                "looks": ["focus_visible": ["outline_style": "solid", "outline_width": 2.0, "outline_color": tint]],
            ]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 140.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 120.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 10.0, "y": 70.0, "w": 120.0, "h": 40.0],
        ]))
        let offset = try XCTUnwrap(p.views[2]), authored = try XCTUnwrap(p.views[3])
        offset.pressPaint.focusShown = true
        offset.updateFocusRing()
        authored.lookState(focus: true)
        func ringed(_ node: NodeView, _ rgb: [CGFloat]) -> Bool {
            guard let stroke = node.focusRing?.strokeColor else { return false }
            var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
            guard UIColor(cgColor: stroke).getRed(&r, green: &g, blue: &b, alpha: &a) else { return false }
            return zip([r, g, b], rgb).allSatisfy { abs($0 - $1) < 0.02 }
        }
        XCTAssertTrue(ringed(offset, [1, 0, 0]) && ringed(authored, [1, 0, 0]), "the accent above them")
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["accent_color": blue]]]))
        waitFor("both rings in the new accent") { ringed(offset, [0, 0, 1]) && ringed(authored, [0, 0, 1]) }
    }

    /// A native field's `:focus-visible color="unset"` is the colour around it (CSS `unset` on
    /// an inherited property), for its text and its own `currentcolor` line; the look gone, its
    /// own colour is back.
    func testAFieldsUnsetLookColourIsItsParentsForItsTextAndLine() throws {
        let session = ExactApp.shared.makeSession(label: "field-unset-ink-ios")
        defer { session.destroy() }
        let p = session.presenter
        let red: [Any] = [255.0, 0.0, 0.0, 255.0], blue: [Any] = [0.0, 0.0, 255.0, 255.0]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["text_color": red, "written": ["text_color"]]],
            ["op": "create", "id": 2, "kind": "input", "props": ["value": "Docs"],
             "style": ["text_color": blue, "written": ["text_color"],
                       "looks": ["focus_visible": ["text_color": NSNull(), "text_decoration_line": "underline"]]]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 60.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 240.0, "h": 40.0],
        ]))
        let node = try XCTUnwrap(p.views[2]), field = try XCTUnwrap(node.field)
        XCTAssertTrue(node.isNativeTextControl)
        func near(_ color: UIColor?, _ rgb: [CGFloat]) -> Bool {
            var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
            guard let color, color.resolvedColor(with: field.traitCollection).getRed(&r, green: &g, blue: &b, alpha: &a) else { return false }
            return zip([r, g, b], rgb).allSatisfy { abs($0 - $1) < 0.02 }
        }
        XCTAssertTrue(near(node.fieldInk, [0, 0, 1]), "its own colour")
        node.lookState(focus: true)
        XCTAssertTrue(near(node.fieldInk, [1, 0, 0]), "the parent's colour")
        XCTAssertTrue(near(field.defaultTextAttributes[.underlineColor] as? UIColor, [1, 0, 0]), "and its line's")
        node.lookState(focus: false)
        XCTAssertTrue(near(node.fieldInk, [0, 0, 1]), "its own colour again")
    }

    /// LLP 1069.011.001 D8 (#3641): iOS `UITextField` keeps Dynamic Type `.body`
    /// across `-exact-control-size` (kinds 6–9 return size 0) and reports the
    /// declared stand-in when authored on a native field or unsizable UIKit control.
    func testControlSizeKeepsTextFieldAtDynamicTypeBodyAndReportsStandIn() throws {
        let engine = TextEngine.pair(resolve: { _ in nil })
        let cache = FieldChromeCache()
        engine.fieldChrome = cache
        Owner.shared.sync { engine.measuring.fieldChrome = cache }
        let body = Owner.shared.sync { TextEngine.controlText(engine.measuring.opaque, 0, 9) }
        XCTAssertGreaterThan(body.size, 0)
        for kind in UInt8(6)...UInt8(9) {
            let answer = Owner.shared.sync { TextEngine.controlText(engine.measuring.opaque, kind, 9) }
            XCTAssertEqual(answer.size, 0, "iOS returns size 0 for field size kind \(kind)")
        }

        let session = ExactApp.shared.makeSession(label: "ios-control-size-standin")
        defer { session.destroy() }
        let input = NodeView(id: 1, kind: "input", presenter: session.presenter)
        input.applyStyle(["control_size": .string("small"), "written": .array([.string("control_size")])])
        let obs = try XCTUnwrap(input.fieldControlSizeObservation)
        XCTAssertEqual(obs["authored"] as? String, "small")
        XCTAssertNil(obs["drawn"], "reports actual font rather than a hardcoded 'body' label")
        let defaultFont = try XCTUnwrap(obs["font"] as? [String: Any])
        XCTAssertEqual(try XCTUnwrap(defaultFont["size"] as? Double),
                       Double(try XCTUnwrap(input.field?.font?.pointSize)), accuracy: 0.01)
        XCTAssertNotNil(obs["standIn"] as? String)

        // Authored font-size=28 alongside -exact-control-size="mini" draws 28pt
        // and reports the displayed 28pt font separately from the UIKit stand-in.
        input.applyStyle([
            "font_size": .number(28),
            "control_size": .string("mini"),
            "written": .array([.string("font_size"), .string("control_size")]),
        ])
        let authoredObs = try XCTUnwrap(input.fieldControlSizeObservation)
        XCTAssertEqual(authoredObs["authored"] as? String, "mini")
        XCTAssertNil(authoredObs["drawn"])
        let authoredFont = try XCTUnwrap(authoredObs["font"] as? [String: Any])
        XCTAssertEqual(try XCTUnwrap(authoredFont["size"] as? Double), 28, accuracy: 0.01)
        XCTAssertNotNil(authoredObs["standIn"] as? String)

        input.applyStyle([:])
        XCTAssertNil(input.fieldControlSizeObservation)

        input.applyStyle(["appearance": .string("none"), "control_size": .string("small")])
        XCTAssertNil(input.fieldControlSizeObservation, "bare input has no native stand-in")

        // Unsized UIKit controls (switch, slider, checkbox) report standIns only when authored.
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "control", "props": ["type": "checkbox", "accessibilityRole": "switch"],
             "style": ["control_size": "small", "written": ["control_size"]]],
            ["op": "create", "id": 12, "kind": "control", "props": ["type": "range", "value": "50"],
             "style": ["control_size": "small", "written": ["control_size"]]],
            ["op": "create", "id": 13, "kind": "control", "props": ["type": "checkbox"], "style": [:]],
            ["op": "children", "id": 10, "ids": [11, 12, 13]],
            ["op": "roots", "ids": [10]],
        ]))
        let swStandIns = p.controls.observation(try XCTUnwrap(p.views[11]))?["standIns"] as? [String: String]
        let rgStandIns = p.controls.observation(try XCTUnwrap(p.views[12]))?["standIns"] as? [String: String]
        let cbStandIns = p.controls.observation(try XCTUnwrap(p.views[13]))?["standIns"] as? [String: String]
        XCTAssertNotNil(swStandIns?["-exact-control-size"])
        XCTAssertNotNil(rgStandIns?["-exact-control-size"])
        XCTAssertNil(cbStandIns)
    }
}
#endif
