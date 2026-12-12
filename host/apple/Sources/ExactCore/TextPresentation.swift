import Foundation
import CExact

/// Optional presentation services. A headless engine installs none.
package protocol TextPresentation: AnyObject {
    func reset()
    func checkpoint() -> () -> Void
    func controlFont(_ engine: TextEngine, size: CGFloat, weight: Int, family: Int, italic: Bool) -> PlatformFont?
    func measure(_ engine: TextEngine, _ request: ExactMeasureRequest) -> ExactMetrics?
    /// Markdown or plain-atom source as display runs, its inline atoms by the
    /// node's `atoms` and `atomFaces` JSON (LLP 1045.000; empty for none), in a
    /// paragraph `rtl` says runs right to left. `plain`: literal source without
    /// Markdown parsing.
    func markdown(_ engine: TextEngine, source: Run, lineHeightRatio: Double?, atoms: String, faces: String, rtl: Bool, plain: Bool) -> [Run]?
    /// Resolve inline pictures after the paragraph has its fitted font sizes.
    func resolveRuns(_ engine: TextEngine, runs: [Run]) -> [Run]
    /// A Markdown or plain-atom text area's value as its editor lays it out:
    /// syntax outside the blocks the field's selection touches (and all syntax
    /// when unfocused) hidden, a link's destination hidden, each atom its pill
    /// (no wider than `width`, when the offer has one); nil where the reader's
    /// runs stand in.
    func editorMarkdown(_ engine: TextEngine, request: ExactMeasureRequest, source: Run, atoms: String, faces: String, rtl: Bool, plain: Bool, width: CGFloat?) -> [Run]?
    /// A run's paint attributes; `scale` is the engine's `lineScale`, which
    /// an inline background's content area rounds to.
    func attributes(_ run: Run, color: [Double], scale: CGFloat, attributes: inout [NSAttributedString.Key: Any])
    /// The paragraph's whole attributed string, once every run's are set:
    /// what spans runs (an inline box's extent) is read here, and the runs
    /// with no text, which have no characters to carry their attributes.
    func finish(_ string: NSMutableAttributedString, empties: [EmptyRun])
}

package extension NSAttributedString.Key {
    /// A truncated line's "…" (`TextEngine.ellipsis`, `clampedLine`).
    static let exactTruncation = NSAttributedString.Key("ExactTruncation")
    /// The block container's token style, shared by layout and raster workers.
    static let exactClampStyle = NSAttributedString.Key("ExactClampStyle")
}

extension TextPresentation {
    package func finish(_ string: NSMutableAttributedString, empties: [EmptyRun]) {}
    package func resolveRuns(_ engine: TextEngine, runs: [Run]) -> [Run] { runs }
    package func markdown(_ engine: TextEngine, source: Run, lineHeightRatio: Double?, atoms: String, faces: String, rtl: Bool) -> [Run]? {
        markdown(engine, source: source, lineHeightRatio: lineHeightRatio, atoms: atoms, faces: faces, rtl: rtl, plain: false)
    }
    package func editorMarkdown(_ engine: TextEngine, request: ExactMeasureRequest, source: Run, atoms: String, faces: String, rtl: Bool, plain: Bool, width: CGFloat?) -> [Run]? { nil }
}

extension ExactMeasureRequest {
    var markupLineHeightRatio: Double? { has_markup_line_height_ratio != 0 ? markup_line_height_ratio : nil }
}
