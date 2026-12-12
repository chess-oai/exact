import Foundation
import QuartzCore
import XCTest
#if os(macOS)
import AppKit
#endif
@testable import ExactKit
@testable import ExactFrameHealth

/// Regression tests for `FrameHealthChart`'s render-server footprint: coarse tiles, throttled glide
/// cadence, coalesced live repaints, and full release of hidden chart layers (#296).
final class FrameHealthChartTests: XCTestCase {
    override class func setUp() {
        super.setUp()
        #if os(macOS)
        _ = NSApplication.shared
        #endif
    }

    private static let palette: FrameHealthCardDrawing.Palette = {
        let gray = { (white: CGFloat) in CGColor(gray: white, alpha: 1) }
        return .init(background: gray(1), label: gray(0), secondaryLabel: gray(0.5), separator: gray(0.9), fill: gray(0.8),
            secondaryFill: gray(0.85), tertiaryFill: gray(0.9), quaternaryFill: gray(0.95), blue: gray(0.3), orange: gray(0.6),
            green: gray(0.4), gray: gray(0.5), dark: false)
    }()

    private static func plots() -> [(chart: Int, area: CGRect, plot: FrameHealthCardDrawing.Plot)] {
        FrameHealthCardDrawing.plots(CGRect(x: 12, y: 206, width: 296, height: 200), .init(reader: FrameHealthCardReader(),
            rates: .init(requestedHz: 60, periodMs: 1000 / 60.0), displayMaximumHz: 60, screen: true), expanded: nil)
    }

    func testGlidingChartsThrottleAnimationRateBatchRepaintsAndReleaseHiddenLayers() throws {
        let host = CALayer(), chart = FrameHealthChart(in: host)
        chart.glides = true
        chart.start()
        var paints = 0
        chart.drawing = { draw in paints += 1; draw() }
        let start = CACurrentMediaTime()
        chart.screenFrame(at: start, work: 0.002, budget: 1 / 60.0)
        chart.configure(Self.plots(), scale: 1, contentsScale: 3, palette: Self.palette)
        let windows = host.sublayers ?? []
        XCTAssertEqual(windows.count, 2)
        XCTAssertTrue(windows.allSatisfy(\.isOpaque), "opaque plot windows avoid alpha blending in the render server")
        let lines = windows.compactMap { $0.sublayers?.first }
        XCTAssertEqual(lines.count, 2)
        for layer in lines { layer.displayIfNeeded() }
        let totalTiles = lines.reduce(0) { $0 + ($1.sublayers?.count ?? 0) }
        XCTAssertLessThanOrEqual(totalTiles, 24, "coarse tiles keep layer count bounded across both plots: \(totalTiles)")
        XCTAssertGreaterThanOrEqual(totalTiles, 14)

        // The glide animation steps at a low cadence (~10 Hz) rather than waking the render server on every 60/120 Hz refresh
        XCTAssertTrue(chart.gliding)
        for layer in lines {
            let glide = try XCTUnwrap(layer.animation(forKey: "glide") as? CABasicAnimation)
            XCTAssertLessThanOrEqual(glide.preferredFrameRateRange.maximum, 12, "glide stays throttled below display refresh")
            XCTAssertGreaterThan(glide.preferredFrameRateRange.minimum, 0)
        }

        // Feed two seconds of 60 Hz frames and present on the card's half-second cadence
        paints = 0
        for step in 1...120 {
            let t = start + Double(step) / 60.0
            chart.screenFrame(at: t, work: 0.002, budget: 1 / 60.0)
            if step.isMultiple(of: 30) {
                chart.tick(at: t)
                chart.drawNow()
            }
        }
        XCTAssertGreaterThanOrEqual(paints, 6, "charts still update during sustained frames")
        XCTAssertLessThanOrEqual(paints, 12, "live gliding batches repaints to ~2 Hz per chart instead of 10 Hz: \(paints)")
        let populated = chart.columns.filter { $0.index >= Int64((start / 0.1).rounded(.down)) && $0.fps > 0 }
        XCTAssertGreaterThanOrEqual(populated.count, 18, "all 0.1 s columns stay populated at full resolution")

        // A read paints newly dirty tiles even within the last painted column
        paints = 0
        chart.screenFrame(at: start + 2.01, work: 0.004, budget: 1 / 60.0)
        chart.tick(at: start + 2.01)
        chart.drawNow()
        XCTAssertEqual(paints, 2, "the card's read repaints both changed plots")

        // Hiding the plots (minimize, Table or Details) removes the glide animations and releases all tile layers.
        chart.configure([], scale: 1, contentsScale: 3, palette: Self.palette)
        XCTAssertFalse(chart.gliding)
        XCTAssertTrue(windows.allSatisfy(\.isHidden))
        XCTAssertTrue(lines.allSatisfy { $0.animation(forKey: "glide") == nil })
        XCTAssertTrue(lines.allSatisfy { ($0.sublayers ?? []).isEmpty }, "hidden plots release their tile layers and images")

        // Restoring rebuilds the tiles and resumes the throttled glide cleanly.
        chart.configure(Self.plots(), scale: 1, contentsScale: 3, palette: Self.palette)
        for layer in lines { layer.displayIfNeeded() }
        XCTAssertTrue(chart.gliding)
        XCTAssertTrue(windows.allSatisfy { !$0.isHidden })
        XCTAssertTrue(lines.allSatisfy { ($0.sublayers ?? []).count >= 7 })
        chart.stop()
    }
}
