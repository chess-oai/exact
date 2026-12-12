#if os(iOS)
import QuartzCore
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactFrameHealth

private final class Drawing: NSObject {
    private let change: () -> Void
    init(_ change: @escaping () -> Void) { self.change = change }
    @objc func tick() { change() }
}

/// What the card costs the app's frames while it measures the screen (LLP 1079.000 §7.4, §8.3).
final class FrameHealthCardCostIOSTests: XCTestCase {
    func testAnInFlightReadingDrawsAfterThatUpdateWithoutAnotherFrame() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UIUpdateLink is available from iOS 18") }
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else {
            throw missing("scene", "a real host window for the frame-health card")
        }
        let (app, overlay) = hostedCard(in: scene)
        let screen = try XCTUnwrap(overlay.screen)
        let card = overlay.card
        let updates = UIUpdateLink(windowScene: scene)
        var previousFigures: String?, laterUpdates = 0, checking = false, checked = false
        updates.addAction(to: .afterUpdateScheduled) { _, _ in
            if previousFigures != nil { laterUpdates += 1 }
        }
        updates.addAction(to: .beforeCATransactionCommit) { link, _ in
            guard previousFigures == nil else { return }
            XCTAssertNotNil(link.currentUpdateInfo())
            previousFigures = card.state.rows[0].1
            let now = CACurrentMediaTime()
            for index in 0..<24 {
                let time = now + Double(index) / 120
                screen.health.record(arrival: time, target: time + 0.01, period: 0, finished: time + 0.002)
            }
            overlay.refresh(now: now + 0.5)
            XCTAssertEqual(card.state.rows[0].1, previousFigures, "the requested reading is held through the app's commit")
        }
        updates.addAction(to: .exactUpdateEnd) { _, _ in
            guard previousFigures != nil, !checking else { return }
            checking = true
            // Check on the same run-loop release, regardless of the two links' callback order
            RunLoop.main.perform(inModes: [.common]) {
                RunLoop.main.perform(inModes: [.common]) { checked = true }
            }
        }
        updates.isEnabled = true
        defer { updates.isEnabled = false }

        let timed = card.drawing
        var paintedReading = false
        card.drawing = { draw in
            if let timed { timed(draw) } else { draw() }
            if let previousFigures, card.state.rows[0].1 != previousFigures {
                XCTAssertNil(updates.currentUpdateInfo(), "the new figures draw outside UIKit's update")
                paintedReading = true
            }
        }
        defer { card.drawing = timed }
        app.backgroundColor = .systemBlue
        waitFor("the requested reading's run-loop turn", cap: 3) { checked }
        XCTAssertTrue(paintedReading, "the requested figures draw when the triggering update ends")
        XCTAssertEqual(laterUpdates, 0, "the card needs no later app update to present the reading")
    }

    func testDraggingKeepsThePlotsLiveAndReleasesTheHeldFigures() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UIUpdateLink is available from iOS 18") }
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else {
            throw missing("scene", "the live frame-health card")
        }
        let (_, overlay) = hostedCard(in: scene)
        let card = overlay.card
        let screen = try XCTUnwrap(overlay.screen)
        let content = try XCTUnwrap(card.subviews.first)
        let plots = (card.layer.sublayers ?? []).filter { $0 !== content.layer && $0.masksToBounds }
        XCTAssertEqual(plots.count, 2)
        let tiles = plots.flatMap { $0.sublayers?.first?.sublayers ?? [] }
        XCTAssertFalse(tiles.isEmpty)

        let touch = FrameHealthIOSTests.CardTouch(card.convert(CGPoint(x: card.bounds.midX, y: card.bounds.midY), to: nil))
        card.touchesBegan([touch], with: nil)
        touch.point.x += 15
        touch.point.y += 12
        touch.time += 0.1
        card.touchesMoved([touch], with: nil)
        XCTAssertEqual(card.drag?.moved, true)
        let figures = card.state.rows[0].1
        let pictures = tiles.map { $0.contents as AnyObject? }

        let now = CACurrentMediaTime()
        for index in 0..<24 {
            let time = now + Double(index) / 120
            screen.scheduled(presented: time, deadline: time + 0.01, now: time)
            screen.completed(presented: time, now: time + 0.002)
        }
        waitFor("a plot tile draws the incoming frames during the drag", cap: 3) {
            card.chart.gliding && zip(tiles, pictures).contains { ($0.contents as AnyObject?) !== $1 }
        }
        XCTAssertEqual(card.state.rows[0].1, figures, "the face holds its figures while the plots update")
        card.touchesEnded([touch], with: nil)
        waitForMainQueue("the released card's presentation")
        XCTAssertNotEqual(card.state.rows[0].1, figures, "release presents the reading held during the drag")
    }

    private func hostedCard(in scene: UIWindowScene) -> (UIView, FrameHealthOverlay) {
        let window = UIWindow(windowScene: scene)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        let health = FrameHealth(enabled: true)
        let overlay = FrameHealthOverlay(health: health)
        overlay.frame = root.view.bounds
        root.view.addSubview(overlay)
        overlay.setVisible(true)
        overlay.layoutIfNeeded()
        overlay.card.drawNow()
        addTeardownBlock {
            overlay.setVisible(false)
            health.destroy()
            window.isHidden = true
        }
        return (root.view, overlay)
    }

    /// Opt-in measurement on the simulator, functional evidence only: the app changes a layer at every refresh for ten
    /// seconds, with the screen observed alone and with the card measuring it, and the report gives each update's
    /// lateness and the card's own work within it. Not a performance gate or a device qualification.
    func testTheCardsOwnWorkWhileTheAppDraws() throws {
        guard ProcessInfo.processInfo.environment["EXACT_FRAME_HEALTH_BENCHMARK"] == "1" else {
            throw XCTSkip("set EXACT_FRAME_HEALTH_BENCHMARK=1 to measure the card's cost")
        }
        guard #available(iOS 18.0, *) else { throw XCTSkip("UIUpdateLink is available from iOS 18") }
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else {
            throw missing("scene", "a real host window for the frame-health card")
        }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        addTeardownBlock { window.isHidden = true }
        let dot = CALayer()
        dot.frame = CGRect(x: 0, y: 600, width: 20, height: 20)
        dot.backgroundColor = UIColor.systemBlue.cgColor
        window.layer.addSublayer(dot)
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        let seconds = 10.0

        /// The app's frames for `seconds`, each recorded in Exact's clock as well, and each update the screen saw.
        func run(_ health: FrameHealth, _ screen: FrameHealthScreen, card view: FrameHealthCardView? = nil) -> [String: Any] {
            var updates: [(late: Bool, card: Double)] = []
            // The face's and the plots' drawing, each part of the card's work, in the main thread's CPU time, which
            // other processes' load on the Mac disturbs less than elapsed time
            var pictures: [String: (count: Int, seconds: Double)] = [:]
            func timed(_ name: String, _ inner: ((() -> Void) -> Void)?) -> (() -> Void) -> Void {
                { draw in
                    let begin = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
                    if let inner { inner(draw) } else { draw() }
                    let entry = pictures[name] ?? (0, 0)
                    pictures[name] = (entry.count + 1, entry.seconds + Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - begin) / 1e9)
                }
            }
            let saved = (view?.drawing, view?.chart.drawing)
            if let view { (view.drawing, view.chart.drawing) = (timed("face", saved.0), timed("plots", saved.1)) }
            defer { if let view { (view.drawing, view.chart.drawing) = saved } }
            screen.completedUpdate = { _, _, deadline, _, finished, _, card in updates.append((finished > deadline, card)) }
            let drawing = Drawing {
                dot.position.x = dot.position.x > 300 ? 10 : dot.position.x + 1
                let t = CACurrentMediaTime()
                health.record(arrival: t, target: t + 1 / 60, period: 1 / 60, finished: t + 0.001)
            }
            let link = CADisplayLink(target: drawing, selector: #selector(Drawing.tick))
            link.add(to: .main, forMode: .common)
            RunLoop.main.run(until: Date().addingTimeInterval(seconds))
            link.invalidate()
            screen.completedUpdate = nil
            let card = updates.map { $0.card * 1000 }.filter { $0 > 0 }.sorted()
            let quantile = { (q: Double) in card.isEmpty ? 0 : card[min(card.count - 1, Int((Double(card.count) * q).rounded(.down)))] }
            let rounded = { (value: Double) in (value * 1000).rounded() / 1000 }
            return ["updates": updates.count, "late": updates.filter(\.late).count,
                "lateWithCardWork": updates.filter { $0.late && $0.card > 0 }.count, "updatesWithCardWork": card.count,
                "cardMsPerSecond": rounded(card.reduce(0, +) / seconds), "cardMsMedian": rounded(quantile(0.5)),
                "cardMsP90": rounded(quantile(0.9)), "cardMsMaximum": rounded(card.last ?? 0),
                "pictures": pictures.mapValues { ["asked": $0.count, "cpuMsPerSecond": rounded($0.seconds * 1000 / seconds),
                    "cpuMsEach": rounded($0.count == 0 ? 0 : $0.seconds * 1000 / Double($0.count))] }]
        }

        // The screen observed with no card: what the observer alone sees of the same workload
        let alone = FrameHealthScreen(), exact = FrameHealth(enabled: true)
        defer { exact.destroy() }
        alone.start(scene)
        let hidden = run(exact, alone)
        alone.stop()
        // The card measuring the screen over the same workload
        let health = FrameHealth(enabled: true)
        defer { health.destroy() }
        let overlay = FrameHealthOverlay(health: health)
        overlay.frame = window.bounds
        window.rootViewController?.view.addSubview(overlay)
        overlay.setVisible(true)
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        let screen = try XCTUnwrap(overlay.screen, "the card measures the screen")
        XCTAssertTrue(overlay.observing)
        let shown = run(health, screen, card: overlay.card)
        overlay.setVisible(false)
        let report: [String: Any] = ["benchmark": "frame-health-card-cost/1", "seconds": seconds, "observerAlone": hidden, "cardShown": shown,
            "qualification": "simulator; functional evidence only", "os": ProcessInfo.processInfo.operatingSystemVersionString,
            "displayMaximumHz": scene.screen.maximumFramesPerSecond, "scale": scene.screen.scale]
        let data = try JSONSerialization.data(withJSONObject: report, options: [.sortedKeys])
        print("FRAME-HEALTH-CARD-COST " + String(decoding: data, as: UTF8.self))
    }

    /// The full card keeps its gliding charts outside `content`'s rounded-corner clip, skips redraws
    /// on unchanged bands, releases chart layers and glide animations when minimized, and continues
    /// capturing genuine app-caused late frames (#296).
    func testFullCardIsolatesChartsSkipsUnchangedBandsAndRetainsGenuineLateFrames() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UIUpdateLink is available from iOS 18") }
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else {
            throw missing("scene", "a real host window for the frame-health card")
        }
        let appWindow = UIWindow(windowScene: scene)
        appWindow.rootViewController = UIViewController()
        appWindow.makeKeyAndVisible()
        addTeardownBlock { appWindow.isHidden = true }

        let cardWindow = ApparatusWindow(windowScene: scene)
        let cardRoot = ApparatusWindowController()
        cardWindow.rootViewController = cardRoot
        cardWindow.windowLevel = .alert + 1
        cardWindow.backgroundColor = .clear
        let health = FrameHealth(enabled: true)
        defer { health.destroy() }
        let overlay = FrameHealthOverlay(health: health)
        overlay.frame = cardRoot.view.bounds
        overlay.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        cardRoot.view.addSubview(overlay)
        cardWindow.isHidden = false
        addTeardownBlock { overlay.setVisible(false); cardWindow.isHidden = true }

        overlay.setVisible(true)
        overlay.layoutIfNeeded()
        overlay.card.drawNow()
        let card = overlay.card
        let content = try XCTUnwrap(card.subviews.first)

        // Chart windows sit on `card.layer` (above `content`) so gliding chart updates never invalidate
        // `content`'s continuous rounded-corner clip pass.
        let chartWindows = (card.layer.sublayers ?? []).filter { $0 !== content.layer && $0.masksToBounds }
        XCTAssertEqual(chartWindows.count, 2, "both plot windows mount on the card layer outside content's rounded mask")
        XCTAssertTrue(chartWindows.allSatisfy { $0.isOpaque && !$0.isHidden })
        XCTAssertTrue((content.layer.sublayers ?? []).allSatisfy { $0.delegate is UIView },
            "content holds only static bands and details, with no animating chart layers inside its rounded clip")

        let lines = chartWindows.compactMap { $0.sublayers?.first }
        let tileCount = lines.reduce(0) { $0 + ($1.sublayers?.count ?? 0) }
        XCTAssertGreaterThanOrEqual(tileCount, 14)
        XCTAssertLessThanOrEqual(tileCount, 24, "coarse tiling bounds chart sublayers: \(tileCount)")

        // Feed frames so the glide animations start and verify their rate is throttled.
        let now = CACurrentMediaTime()
        for step in 0..<10 {
            let t = now + Double(step) / 60.0
            overlay.screen?.scheduled(presented: t + 1 / 60.0, deadline: t + 1 / 60.0, now: t)
            overlay.screen?.completed(presented: t + 1 / 60.0, now: t + 0.002)
        }
        card.chart.tick(at: CACurrentMediaTime())
        card.drawNow()
        for layer in lines {
            let glide = try XCTUnwrap(layer.animation(forKey: "glide") as? CABasicAnimation)
            XCTAssertLessThanOrEqual(glide.preferredFrameRateRange.maximum, 12)
        }

        // Unchanged reads ask zero band layers to display; changing only figures asks only the figures band.
        let savedDrawing = card.drawing
        var faceDraws = 0
        card.drawing = { draw in faceDraws += 1; savedDrawing?(draw) ?? draw() }
        defer { card.drawing = savedDrawing }
        card.update(card.presentation)
        card.drawNow()
        XCTAssertEqual(faceDraws, 0, "an unchanged presentation skips BandView.display() completely")

        var changed = card.presentation
        changed.rows = [("Last 0.5s", "59", "0%"), ("Last 5s", "60", "0%")]
        card.update(changed)
        card.drawNow()
        XCTAssertEqual(faceDraws, 1, "changing only figures redraws only the figures band")

        // Minimizing frees chart tiles and removes glide animations; restoring repaints previously hidden bands.
        card.activate?(.minimize)
        overlay.layoutIfNeeded()
        XCTAssertTrue(card.minimized)
        XCTAssertTrue(chartWindows.allSatisfy(\.isHidden))
        XCTAssertTrue(lines.allSatisfy { $0.animation(forKey: "glide") == nil && ($0.sublayers ?? []).isEmpty })

        card.activate?(.minimize)
        overlay.layoutIfNeeded()
        card.drawNow()
        XCTAssertFalse(card.minimized)
        XCTAssertTrue(chartWindows.allSatisfy { !$0.isHidden })
        XCTAssertTrue(lines.allSatisfy { ($0.sublayers ?? []).count >= 7 })

        // Genuine app-caused late work (synchronous and deferred canvas pending work) is still counted and retained.
        let base = CACurrentMediaTime() + 1.0
        health.sending(FrameHealth.canvas, start: base, deadline: base + 1 / 60.0)
        health.record(arrival: base + 0.0005, target: base + 1 / 60.0, period: 1 / 60.0, finished: base + 0.002, sent: FrameHealth.canvas)
        health.landed(FrameHealth.canvas, at: base + 0.030)
        health.record(arrival: base + 0.033, target: base + 0.050, period: 1 / 60.0, finished: base + 0.055)
        XCTAssertGreaterThanOrEqual(health.snapshot().late, 2, "genuine pending-canvas and callback late frames remain recorded")
        let report = FrameHealthReport.snapshot(health: health, session: nil, now: base + 0.06)
        let columns = try XCTUnwrap(report["columns"] as? [String])
        let flagsIdx = try XCTUnwrap(columns.firstIndex(of: "flags"))
        let hitches = try XCTUnwrap(report["hitches"] as? [[Any]])
        XCTAssertTrue(hitches.contains { (($0[flagsIdx] as? UInt64) ?? 0) & 128 != 0 }, "pending late canvas work reaches the report")
        XCTAssertTrue(hitches.contains { (($0[flagsIdx] as? UInt64) ?? 0) & 2 != 0 }, "late synchronous callback work reaches the report")
    }
}
#endif
