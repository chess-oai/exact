#if os(iOS)
import CoreText
import UIKit
import XCTest
@testable import ExactKit

/// Dynamic Type on the iOS host (LLP 1115 D3; LLP 1116.011 D2.4, round 13's
/// weather at accessibility text sizes). A text role (`-exact-headline`) is
/// the platform's size for the reader's category, read from the schema's
/// ramp at the root font size the host tells the kernel; the host then
/// measures and draws the font the kernel names, so a row grows with its
/// text as UIKit's do. What does not follow is what the author wrote in px
/// (`width=48`): the weather's day label overlapped its icon because its box
/// stayed 48 points while its text became 33 (the author's, LLP 1115 D1).
/// UIKit, so a simulator runs it: bun host/apple/build.mjs --test --ios
final class DynamicTypeIOSTests: XCTestCase {
    /// Every category the user can pick, by name: xSmall to AX5.
    private static let categories: [UIContentSizeCategory] = [
        .extraSmall, .small, .medium, .large, .extraLarge, .extraExtraLarge, .extraExtraExtraLarge,
        .accessibilityMedium, .accessibilityLarge, .accessibilityExtraLarge,
        .accessibilityExtraExtraLarge, .accessibilityExtraExtraExtraLarge,
    ]
    private static let uikit: [String: UIFont.TextStyle] = [
        "largeTitle": .largeTitle, "title1": .title1, "title2": .title2, "title3": .title3, "headline": .headline,
        "body": .body, "callout": .callout, "subheadline": .subheadline, "footnote": .footnote,
        "caption1": .caption1, "caption2": .caption2,
    ]

    private struct Style {
        let name: String
        let sizes: [Double]
        let pitches: [Double]
    }

    private func ramp() throws -> (bodies: [Double], styles: [Style]) {
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .appendingPathComponent("../../../../kernel/tables/schema.json").standardized
        let schema = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let bodies = try XCTUnwrap(schema["textStyleBodies"] as? [Double])
        let rows = try XCTUnwrap(schema["textStyles"] as? [[Any]])
        return (bodies, try rows.map { row in
            let leading = try XCTUnwrap(row[6] as? [Any])
            return Style(name: try XCTUnwrap(row[2] as? String), sizes: try XCTUnwrap(row[5] as? [Double]),
                         pitches: try XCTUnwrap(leading[1] as? [Double]))
        })
    }

    private func traits(_ category: UIContentSizeCategory) -> UITraitCollection {
        UITraitCollection(preferredContentSizeCategory: category)
    }

    /// A text role's size is UIKit's at every category, the accessibility
    /// ones included: what `-exact-headline` is at AX2 is what a hand-built
    /// label with `UIFont.preferredFont(forTextStyle: .headline)` is.
    func testTheRampIsUIKitsAtEveryContentSizeCategory() throws {
        let (bodies, styles) = try ramp()
        XCTAssertEqual(styles.count, Self.uikit.count)
        for category in Self.categories {
            let t = traits(category)
            let body = UIFont.preferredFont(forTextStyle: .body, compatibleWith: t).pointSize
            let column = try XCTUnwrap(bodies.firstIndex(where: { abs($0 - Double(body)) < 0.5 }),
                                       "\(category.rawValue): UIKit's body \(body) is a row of the ramp's bodies \(bodies)")
            for row in styles {
                let style = try XCTUnwrap(Self.uikit[row.name], row.name)
                let font = UIFont.preferredFont(forTextStyle: style, compatibleWith: t)
                let pitch = (font.ascender - font.descender + font.leading).rounded()
                let context = "\(row.name) at \(category.rawValue) (body \(body))"
                XCTAssertEqual(Double(font.pointSize), row.sizes[column], accuracy: 0.5, context)
                XCTAssertEqual(Double(pitch), row.pitches[column], context)
            }
        }
    }

    func testWrappedBodyTextUsesThePitchOfAUIKitBodyLabel() throws {
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_BODY_LEADING_PLAN"])
        let session = ExactApp.shared.makeSession(label: "body-leading")
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: path)),
                                  size: CGSize(width: 320, height: 800)).error)
        session.apply(session.runtime.setRootFontSize(17))
        func node(_ name: String) throws -> NodeView {
            try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == name }, name)
        }
        let body = try node("body"), fixed = try node("fixed"), footnote = try node("footnote")
        let label = UILabel()
        label.numberOfLines = 0
        label.font = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traits(.large))
        func labelHeight(_ text: String) -> CGFloat {
            label.text = text
            return label.sizeThatFits(CGSize(width: body.contentBox().width, height: 480)).height
        }
        let pitch = labelHeight("A word A word A word") - labelHeight("A word A word")
        XCTAssertEqual(pitch, 22, accuracy: 1e-6)
        XCTAssertEqual(body.layoutBounds.height, 66)
        let lines = try XCTUnwrap(body.paragraphLayout())
        XCTAssertEqual(lines.baselines, [17, 39, 61])
        XCTAssertEqual(fixed.layoutBounds.height, 60)
        XCTAssertEqual(try XCTUnwrap(fixed.paragraphLayout()).lineBottoms, [20, 40, 60])
        XCTAssertEqual(footnote.layoutBounds.height, 18)

        let input = try node("input")
        XCTAssertNil(input.usedLineHeight)
        XCTAssertEqual(try XCTUnwrap(input.field?.font).pointSize, 17)
        func lineAdvance(_ area: UITextView, _ name: String) throws -> CGFloat {
            let manager = try XCTUnwrap(area.textLayoutManager, name)
            manager.ensureLayout(for: manager.documentRange)
            var baselines: [CGFloat] = []
            manager.enumerateTextLayoutFragments(from: manager.documentRange.location, options: [.ensuresLayout]) { fragment in
                for line in fragment.textLineFragments where line.characterRange.length > 0 {
                    baselines.append(fragment.layoutFragmentFrame.minY + line.typographicBounds.minY + line.glyphOrigin.y)
                }
                return true
            }
            XCTAssertEqual(baselines.count, 2, name)
            return try XCTUnwrap(baselines.last, name) - XCTUnwrap(baselines.first, name)
        }
        // A fixed font follows TextKit's normal lines for that face, independent
        // of the body font's Dynamic Type leading.
        let normal = UITextView(usingTextLayoutManager: true)
        normal.frame.size = CGSize(width: 320, height: 100)
        normal.font = .systemFont(ofSize: 17)
        normal.text = "A word\nA word"
        let normalAdvance = try lineAdvance(normal, "UIKit's fixed font")
        let fields: [(String, CGFloat?, CGFloat)] = [
            ("native-area", nil, 22), ("bare-area", 22, 22),
            ("fixed-area", nil, normalAdvance), ("authored-area", 28, 28),
        ]
        for (name, height, advance) in fields {
            let field = try node(name)
            XCTAssertEqual(field.usedLineHeight, height, name)
            let area = try XCTUnwrap(field.textArea, name)
            XCTAssertEqual(try lineAdvance(area, name), advance, accuracy: 0.01, name)
        }
    }

    func testTheSameSessionMeasuresAndDrawsAtItsCurrentRootSize() throws {
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_BODY_LEADING_PLAN"])
        let session = ExactApp.shared.makeSession(label: "dynamic-body-leading")
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: path)),
                                  size: CGSize(width: 320, height: 800)).error)
        let cases: [(Double, CGFloat)] = [(17, 22), (16, 21), (17, 22), (19, 24)]
        for (size, pitch) in cases {
            let batch = session.runtime.setRootFontSize(size)
            XCTAssertNil(batch.error)
            session.apply(batch)
            for name in ["body", "inline-body"] {
                let node = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == name }, name)
                XCTAssertEqual(node.usedLineHeight, pitch, name)
                XCTAssertEqual(node.textRun("").size, CGFloat(size), name)
                if name == "inline-body" { XCTAssertFalse(node.inlineText.isEmpty) }
                XCTAssertEqual(node.layoutBounds.height, 3 * pitch, name)
                let drawn = try XCTUnwrap(node.paragraphLayout(), name)
                XCTAssertEqual(drawn.lineBottoms, [pitch, 2 * pitch, 3 * pitch], name)
                XCTAssertEqual(zip(drawn.baselines.dropFirst(), drawn.baselines).map { $0 - $1 }, [pitch, pitch], name)
                for line in drawn.lines {
                    let glyphs = try XCTUnwrap((CTLineGetGlyphRuns(line) as? [CTRun])?.first, name)
                    let attributes = CTRunGetAttributes(glyphs) as NSDictionary
                    let font = try XCTUnwrap(attributes[kCTFontAttributeName] as? UIFont, name)
                    XCTAssertEqual(font.pointSize, CGFloat(size), name)
                }
            }
        }
    }

    /// The host measures the font the kernel names at the size it names, so
    /// the width laid out for a role's text at an accessibility size is the
    /// width UIKit's own label draws it at (the font is the same: the system
    /// font at that size and weight), and it grows from the default size's by
    /// the ramp rather than staying where it was.
    func testATextRoleAtAnAccessibilitySizeIsMeasuredAtThatSize() throws {
        let (bodies, styles) = try ramp()
        let engine = TextEngine(resolve: { _ in nil })
        func measured(_ text: String, size: Double, weight: Int) -> CGFloat {
            let run = Run(text: text, size: CGFloat(size), weight: weight, family: 0, italic: false, lineHeight: nil, letterSpacing: 0)
            let spec = Spec(runs: [run], align: 0, lineClamp: 0, color: [0, 0, 0, 255], strut: run)
            return engine.paragraph(spec, width: 10_000).width
        }
        let headline = try XCTUnwrap(styles.first { $0.name == "headline" })
        var widths: [UIContentSizeCategory: CGFloat] = [:]
        for category in [UIContentSizeCategory.large, .accessibilityLarge, .accessibilityExtraExtraExtraLarge] {
            let t = traits(category)
            let body = UIFont.preferredFont(forTextStyle: .body, compatibleWith: t).pointSize
            let size = headline.sizes[try XCTUnwrap(bodies.firstIndex(where: { abs($0 - Double(body)) < 0.5 }))]
            // `-exact-headline` is semibold (the schema's weight).
            let ours = measured("Today", size: size, weight: 600)
            let label = UILabel()
            label.font = UIFont.preferredFont(forTextStyle: .headline, compatibleWith: t)
            label.text = "Today"
            let theirs = label.sizeThatFits(CGSize(width: 10_000, height: 10_000)).width
            XCTAssertEqual(Double(ours), Double(theirs), accuracy: 1.5, "\(category.rawValue): \(size)-point headline, ours against UIKit's label")
            widths[category] = ours
        }
        let large = try XCTUnwrap(widths[.large]), ax2 = try XCTUnwrap(widths[.accessibilityLarge]), ax5 = try XCTUnwrap(widths[.accessibilityExtraExtraExtraLarge])
        XCTAssertGreaterThan(ax2, large * 1.8, "33 points are nearly twice 17: the day label outgrows a 48-point box")
        XCTAssertGreaterThan(large, 40, "and at the default size it fits one, with little to spare")
        XCTAssertLessThan(large, 48)
        XCTAssertGreaterThan(ax2, 48 * 1.5)
        XCTAssertGreaterThan(ax5, ax2, "and the largest setting grows again")
    }

    func testControlTextChangedWhileServingOwnerDefersToNextMainTurn() throws {
        let session = ExactApp.shared.makeSession(label: "control-text-serving-main")
        defer { session.destroy() }
        let view = ExactView(session: session)
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 600))
        window.addSubview(view)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        view.traitOverrides.preferredContentSizeCategory = .large
        view.layoutIfNeeded()
        session.primeControlText()
        let beforeTraits = view.traitCollection

        // Change Dynamic Type category while main is serving the owner so the trait callback sees `isServingMain`.
        var owedInside = false
        var cacheUnchangedInside = false
        Owner.shared.sync {
            Owner.shared.callMain {
                XCTAssertTrue(Owner.shared.isServingMain)
                view.traitOverrides.preferredContentSizeCategory = .accessibilityExtraLarge
                view.updateTraitsIfNeeded()
                session.controlTextChanged()
                owedInside = session.controlTextOwed
                cacheUnchangedInside = !session.fieldChrome.configure(beforeTraits)
            }
        }
        XCTAssertTrue(owedInside, "must defer while main serves the owner instead of consuming the cache update")
        XCTAssertTrue(cacheUnchangedInside, "cache stayed at .large while main served the owner")
        let deadline = Date().addingTimeInterval(2)
        while session.controlTextOwed, Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
        }
        XCTAssertFalse(session.controlTextOwed, "deferred call ran on the next main turn")
        XCTAssertFalse(session.fieldChrome.configure(view.traitCollection), "fieldChrome cache took the deferred trait change")
    }
}
#endif
