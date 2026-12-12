#if os(iOS) || os(macOS)
#if os(iOS)
import UIKit
#else
import AppKit
#endif
import XCTest
@testable import ExactKit

/// Contract motion that Core Animation plays and the agent's clock holds is read where it is seen (#3829), as the web
/// reads a running animation. The animation leaves the model at rest, so a read of the model alone cannot tell motion
/// that runs from motion a Reduce Motion branch switched off.
final class AgentHeldMotionTests: XCTestCase {
    #if os(iOS)
    private var window: UIWindow?
    #else
    private var window: NSWindow?
    #endif
    private var session: ExactSession?
    private var agent: Agent?
    /// The clock's time when `show` mounted the motion.
    private var start = 0.0

    override func tearDown() {
        #if os(macOS)
        session?.presenter.dialogs.reset()
        #endif
        session?.destroy(); session = nil
        agent = nil
        #if os(iOS)
        window?.isHidden = true
        #else
        window?.close()
        #endif
        window = nil
        super.tearDown()
    }

    @MainActor
    func testLayoutAndSampleReadHeldMotionAtTheAgentsClock() throws {
        try showMotion()
        let note = try XCTUnwrap(try view("note").layer as CALayer?), tile = try XCTUnwrap(try view("tile").layer as CALayer?)
        let flip = try XCTUnwrap(try view("flip").layer as CALayer?)
        let models = (note.transform, tile.opacity, flip.transform)
        for name in ["note", "dash", "chip"] {
            XCTAssertNotNil((try view(name).layer as CALayer?)?.animationKeys(), "Core Animation plays \(name)'s motion")
        }
        try assertLayout(rise: 24, width: 50, "at its first frame")
        try assertPainted(rise: 24, chip: [0, 255, 0], "at its first frame")
        try assertMark(flipped: true, "at its first frame")
        try clock(210)
        try assertLayout(rise: 12, width: 75, "half way")
        try clock(700)
        try assertLayout(rise: 0, width: 100, "once it ended")
        // #ede6ff at 55% over white.
        try assertTile([245, 241, 255], "half way through its pulse")
        XCTAssertTrue(CATransform3DEqualToTransform(note.transform, models.0), "a read leaves the model as it was")
        XCTAssertEqual(tile.opacity, models.1, "a read leaves the model as it was")
        XCTAssertTrue(CATransform3DEqualToTransform(flip.transform, models.2), "a read leaves the model as it was")

        // Switched off, as a Reduce Motion branch does: at rest at once, where motion started again would show its
        // first frame, and at full colour where a pulse started again would be half way.
        try press("still")
        try press("show")
        try press("show")
        try assertLayout(rise: 0, width: 100, "with no motion")
        try assertPainted(rise: 0, chip: [0, 0, 255], "with no motion")
        try assertMark(flipped: false, "with no motion")
        try clock(1400)
        try assertTile([237, 230, 255], "with no motion")
    }

    /// An animated 2D `transform` (`skewX` + `scaleY`) is sampled per frame on
    /// the agent's held clock: `layout`, `sample`, and native hit testing all
    /// agree with the sheared parallelogram at t = 0, midpoint, and rest (`none`).
    @MainActor
    func testAnimatedBoxTransformSamplesMatrixHitsAndAgentLayout() throws {
        try showMotion()
        let slant = try view("slant")
        let parent = try XCTUnwrap(slant.superview)
        // t = 0: skewX(20deg) scaleY(1.2) about (0, 0) on 100x60 at (200, 280).
        let b0 = try box("slant")
        XCTAssertEqual(b0.height, 72.0, accuracy: 0.5, "scaleY(1.2) at t = 0")
        XCTAssertEqual(b0.width, 100.0 + 72.0 * tan(20.0 * .pi / 180.0), accuracy: 0.8, "skewX(20deg) width at t = 0")

        // t = 210ms (midpoint): skewX(10deg) scaleY(1.1) -> height 66, shear shift at dy=60 is 60*tan(10deg) ~= 10.58.
        try clock(210)
        let bMid = try box("slant")
        XCTAssertEqual(bMid.height, 66.0, accuracy: 0.5, "scaleY(1.1) at midpoint")
        XCTAssertEqual(bMid.width, 100.0 + 66.0 * tan(10.0 * .pi / 180.0), accuracy: 0.8, "skewX(10deg) width at midpoint")
        try assertPixel(at: CGPoint(x: 306, y: 340), [37, 99, 235], "inside sheared overhang at midpoint")
        try assertPixel(at: CGPoint(x: 204, y: 340), [255, 255, 255], "outside left slanted edge at midpoint")
        #if os(iOS)
        XCTAssertTrue(parent.hitTest(CGPoint(x: 306, y: 340), with: nil) === slant, "iOS hits sheared overhang")
        XCTAssertFalse(parent.hitTest(CGPoint(x: 204, y: 340), with: nil) === slant, "iOS misses outside left slanted edge")
        #else
        let hitAt: (CGFloat, CGFloat) -> NSView? = { x, y in
            parent.hitTest(parent.superview!.convert(NSPoint(x: x, y: y), from: parent))
        }
        XCTAssertTrue(hitAt(306, 340) === slant, "macOS hits sheared overhang")
        XCTAssertFalse(hitAt(204, 340) === slant, "macOS misses outside left slanted edge")
        #endif

        // t = 700ms (ended at `none`): upright 100x60 at (200, 280).
        try clock(700)
        let bEnd = try box("slant")
        XCTAssertEqual(bEnd.width, 100.0, accuracy: 0.5, "upright width at rest")
        XCTAssertEqual(bEnd.height, 60.0, accuracy: 0.5, "upright height at rest")
        #if os(iOS)
        XCTAssertFalse(parent.hitTest(CGPoint(x: 306, y: 335), with: nil) === slant, "iOS misses former overhang at rest")
        XCTAssertTrue(parent.hitTest(CGPoint(x: 204, y: 335), with: nil) === slant, "iOS hits upright left edge at rest")
        #else
        XCTAssertFalse(hitAt(306, 335) === slant, "macOS misses former overhang at rest")
        XCTAssertTrue(hitAt(204, 335) === slant, "macOS hits upright left edge at rest")
        #endif
    }

    /// A platform view's own paused animation is not Contract motion: a read writes no model of its layer, which
    /// would tell its observers of a value it never had.
    @MainActor
    func testAReadLeavesAPlatformLayersPausedAnimationAlone() throws {
        try showMotion()
        let beside = PausedLayer(), inside = PausedLayer()
        let tile = try XCTUnwrap(try view("tile").layer as CALayer?)
        // The first layer above the session's views.
        var ground = tile
        while let up = ground.superlayer, ground.delegate is NodeView { ground = up }
        ground.addSublayer(beside)
        tile.addSublayer(inside)
        defer { beside.removeFromSuperlayer(); inside.removeFromSuperlayer() }
        CATransaction.flush()
        _ = try box("tile")
        _ = try pixel(at: CGPoint(x: 2, y: 2))
        XCTAssertEqual(beside.writes, 0, "a layer beside the session's")
        XCTAssertEqual(inside.writes, 0, "a layer inside a box")
    }

    /// A read visits the layers of the boxes that hold Contract motion and no others, and a stale id is refused before
    /// it visits any.
    @MainActor
    func testAReadVisitsOnlyTheBoxesThatHoldContractMotion() throws {
        try showMotion()
        let idle = CountingLayer(), moving = CountingLayer()
        try XCTUnwrap(try view("rest").layer as CALayer?).addSublayer(idle)
        try XCTUnwrap(try view("tile").layer as CALayer?).addSublayer(moving)
        defer { idle.removeFromSuperlayer(); moving.removeFromSuperlayer() }
        CATransaction.flush()
        _ = try box("tile")
        XCTAssertEqual(idle.visits, 0, "a layer in a box that holds no motion")
        XCTAssertGreaterThan(moving.visits, 0, "a layer in a box that holds motion")
        let visits = moving.visits
        let stale = try ask(["op": "layout", "id": 999_999, "native": ["depth": 1, "limit": 1]])
        XCTAssertNotNil(stale["error"], "\(stale)")
        XCTAssertEqual(moving.visits, visits, "a stale id's native walk")
    }

    /// Without the agent's clock, a box's held motion shows in its box as the agent's does, but motion on the wall
    /// clock keeps to `presented` (LLP 1035.002 D4). Held and running motion on one property cannot be told apart in
    /// what Core Animation shows, so there the box keeps its model.
    @MainActor
    func testHeldMotionBesideRunningMotionKeepsTheModel() throws {
        try boot()
        try press("show")
        let session = try XCTUnwrap(session), frame = session.now() + 16
        session.apply(session.runtime.tick(now: frame, frame: frame))
        let mixed = try XCTUnwrap(try view("mixed").layer as CALayer?)
        func speed(_ keyPath: String) -> Float? {
            (mixed.animationKeys() ?? []).compactMap { mixed.animation(forKey: $0) as? CAPropertyAnimation }.first { $0.keyPath == keyPath }?.speed
        }
        XCTAssertEqual(speed("transform.translation.x"), 1, "the slide runs")
        XCTAssertEqual(speed("transform.scale.x"), 0, "the half scale is held")
        let rest = try box("rest")
        let paused = try geometry("paused")
        XCTAssertEqual(paused.target.width, 50, accuracy: 0.5, "the held half scale, alone on its box")
        XCTAssertEqual(try box("paused").width, 50, accuracy: 0.5, "the held half scale, alone on its box")
        let both = try geometry("mixed")
        XCTAssertEqual(both.target.minX, rest.minX, accuracy: 0.5, "the running slide is not the model's")
        XCTAssertEqual(both.target.width, 100, accuracy: 0.5, "a transform the slide also drives keeps the model")
        XCTAssertEqual(try box("mixed").minX, rest.minX, accuracy: 0.5, "the running slide is not the viewport's")
        let presented = try XCTUnwrap(both.presented, "the mixed box's presentation")
        XCTAssertEqual(presented.midX - both.target.midX, 40, accuracy: 0.5, "the slide shows in `presented`")
        XCTAssertEqual(presented.width, 50, accuracy: 0.5, "the held scale shows in `presented`")
    }

    #if os(macOS)
    /// A box in a dialog's sheet, a window other than the page's, is read where it is drawn, through the screen, as a
    /// box at rest is: held motion and an authored translate each put it 24 points below the box at rest.
    @MainActor
    func testABoxInASheetIsReadWhereItIsDrawn() throws {
        try showMotion()
        let session = try XCTUnwrap(session)
        session.presenter.dialogs.painted = false
        session.presenter.dialogCommand("showModal", "sheet")
        let sheet = try XCTUnwrap(try view("sheet-rest").window)
        XCTAssertTrue(window?.attachedSheet === sheet, "the dialog is AppKit's sheet")
        for space in ["viewport", "window", "screen"] {
            let rest = try box("sheet-rest", in: space)
            for name in ["sheet-note", "sheet-moved"] {
                let moved = try box(name, in: space)
                XCTAssertEqual(moved.minX, rest.minX, accuracy: 0.5, "\(name)'s left in the \(space)")
                XCTAssertEqual(moved.minY - rest.minY, 24, accuracy: 0.5, "\(name)'s drop in the \(space)")
            }
        }
    }

    /// `layout <id>` reports `window` and `screen` frames through CSS `translate`, matching `viewport`.
    @MainActor
    func testLayoutWindowAndScreenFramesIncludeTranslate() throws {
        _ = NSApplication.shared
        let source = """
        component App
          view
            column position="relative" width=360 height=420
              box position="absolute" left=200 top=320 width=40 height=30 testId="rest"
              box position="absolute" left=200 top=320 width=40 height=30 translate="10px 10px" testId="moved"
        """
        let session = ExactApp.shared.makeSession(label: "agent-translate-spaces")
        self.session = session
        let size = CGSize(width: 360, height: 420)
        let window = NSWindow(contentRect: NSRect(x: 120, y: 140, width: size.width, height: size.height),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = ExactView(session: session)
        window.orderFront(nil)
        self.window = window
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: size).error)
        agent = Agent(session: session)

        for space in ["viewport", "window", "screen"] {
            let rest = try box("rest", in: space)
            let moved = try box("moved", in: space)
            XCTAssertEqual(moved.minX - rest.minX, 10, accuracy: 0.5, "x shift in \(space)")
            XCTAssertEqual(moved.minY - rest.minY, 10, accuracy: 0.5, "y shift in \(space)")
        }
    }
    #endif

    #if os(iOS)
    /// A canvas child its surface places keeps the opacity its writers asked for aside, and its layer's stays 1
    /// (`NodeLayer.drawnElsewhere`): showing held motion must not swap the one for the other.
    @MainActor
    func testAPlacedCanvasChildKeepsItsOwnOpacity() throws {
        try showMotion()
        let child = NodeLayer()
        child.frame = CGRect(x: 0, y: 0, width: 20, height: 20)
        child.opacity = 0.5
        child.drawnElsewhere = true
        try XCTUnwrap(window).layer.addSublayer(child)
        defer { child.removeFromSuperlayer() }
        let pulse = CABasicAnimation(keyPath: "opacity")
        (pulse.fromValue, pulse.toValue, pulse.duration, pulse.fillMode) = (0.55, 0.55, 1, .both)
        (pulse.speed, pulse.isRemovedOnCompletion, pulse.holdsContractMotion) = (0, false, true)
        child.add(pulse, forKey: "pulse")
        CATransaction.flush()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        let put = child.showHeldMotion()
        put()
        CATransaction.commit()
        child.drawnElsewhere = false
        XCTAssertEqual(child.opacity, 0.5, "the opacity its writers asked for, once its canvas lets it go")
    }
    #endif

    /// Boots the fixture in a window, takes the clock, presses `show` and holds the motion at its first frame.
    @MainActor
    private func showMotion() throws {
        try boot()
        XCTAssertNil(try ask(["op": "clock", "take": true])["error"])
        try press("show")
        start = try XCTUnwrap(session?.clock)
        try clock(0)
    }

    /// Boots the fixture in a window.
    @MainActor
    private func boot() throws {
        let plan = try fixturePlan("AGENT_HELD_MOTION")
        let session = ExactApp.shared.makeSession(label: "agent-held-motion")
        self.session = session
        let size = CGSize(width: 390, height: 600)
        #if os(iOS)
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(origin: .zero, size: size))
        window.frame = CGRect(origin: .zero, size: size)
        session.presenter.viewport.frame = window.bounds
        window.addSubview(session.presenter.viewport)
        window.makeKeyAndVisible()
        #else
        _ = NSApplication.shared
        let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = ExactView(session: session)
        window.orderFront(nil)
        #endif
        self.window = window
        XCTAssertNil(session.boot(plan: plan, size: size).error)
        agent = Agent(session: session)
    }

    private func ask(_ req: [String: Any]) throws -> [String: Any] {
        let agent = try XCTUnwrap(agent), pipe = Pipe(), saved = Agent.out
        Agent.out = pipe.fileHandleForWriting
        defer { Agent.out = saved }
        agent.handle(op: try XCTUnwrap(req["op"] as? String), req, line: String(decoding: try JSONSerialization.data(withJSONObject: req), as: UTF8.self))
        try pipe.fileHandleForWriting.close()
        return try XCTUnwrap(JSONSerialization.jsonObject(with: try XCTUnwrap(pipe.fileHandleForReading.readToEnd())) as? [String: Any])
    }

    private func clock(_ ms: Double) throws { XCTAssertNil(try ask(["op": "clock", "to": start + ms])["error"]) }

    private func view(_ name: String) throws -> NodeView {
        try XCTUnwrap(try XCTUnwrap(session).presenter.views.values.first { $0.props["testId"] == name }, name)
    }

    private func press(_ name: String) throws {
        let session = try XCTUnwrap(session)
        session.apply(session.runtime.press(try view(name).id, now: session.now()))
    }

    /// `layout <name>`'s box in `space`: the viewport, which `expect layout` reads, the window or the screen.
    private func box(_ name: String, in space: String = "viewport") throws -> CGRect {
        let reply = try ask(["op": "layout", "id": Int(try view(name).id)])
        let spaces = try XCTUnwrap((reply["node"] as? [String: Any])?["space"] as? [String: Any], "\(reply)")
        let r = try XCTUnwrap(spaces[space] as? [String: Double], "\(spaces)")
        return CGRect(x: try XCTUnwrap(r["x"]), y: try XCTUnwrap(r["y"]), width: try XCTUnwrap(r["w"]), height: try XCTUnwrap(r["h"]))
    }

    /// `layout <name>`'s `geometry`: its `target` box, the model's, and its `presented` one, nil where unavailable.
    private func geometry(_ name: String) throws -> (target: CGRect, presented: CGRect?) {
        let reply = try ask(["op": "layout", "id": Int(try view(name).id)])
        let geometry = try XCTUnwrap((reply["node"] as? [String: Any])?["geometry"] as? [String: Any], "\(reply)")
        func rect(_ value: Any?) -> CGRect? {
            guard let r = value as? [String: Double], let x = r["x"], let y = r["y"], let w = r["w"], let h = r["h"] else { return nil }
            return CGRect(x: x, y: y, width: w, height: h)
        }
        return (try XCTUnwrap(rect(geometry["target"]), "\(geometry)"), rect(geometry["presented"]))
    }

    /// The pixel at `point` in sRGB bytes, as `expect sample` reads it.
    private func pixel(at point: CGPoint) throws -> [Double] {
        let reply = try ask(["op": "sample", "points": [[Double(point.x), Double(point.y)]], "strict": true])
        let linear = try XCTUnwrap((reply["values"] as? [[Double]])?.first, "\(reply)")
        return linear.prefix(3).map { v in (max(0, min(1, v <= 0.0031308 ? 12.92 * v : 1.055 * pow(v, 1 / 2.4) - 0.055)) * 255).rounded() }
    }

    private func assertPixel(at point: CGPoint, _ expected: [Double], _ what: String, line: UInt = #line) throws {
        let shown = try pixel(at: point)
        for (channel, value) in zip(shown, expected) { XCTAssertEqual(channel, value, accuracy: 3, "\(what): \(shown)", line: line) }
    }

    private func assertLayout(rise: CGFloat, width: CGFloat, _ when: String, line: UInt = #line) throws {
        for name in ["note", "dash"] {
            XCTAssertEqual(try box(name).maxY - box("rest").maxY, rise, accuracy: 0.5, "\(name)'s rise \(when)", line: line)
        }
        for space in ["viewport", "window", "screen"] {
            XCTAssertEqual(try box("grow", in: space).width, width, accuracy: 0.5, "the growing box's width in the \(space) \(when)", line: line)
        }
        XCTAssertEqual(try box("chip").width, width, accuracy: 0.5, "the colour box's width \(when)", line: line)
    }

    /// The box macOS draws in `draw(_:)`, where it is shown and where it rests, and the colour of the box that grows
    /// as its colour changes. On macOS, a scale a read writes makes AppKit display the box again during the read.
    private func assertPainted(rise: CGFloat, chip: [Double], _ when: String, line: UInt = #line) throws {
        let dash = try box("dash"), colour = try box("chip")
        try assertPixel(at: CGPoint(x: dash.midX, y: dash.midY), [255, 0, 0], "the drawn box \(when)", line: line)
        if rise > 0 {
            try assertPixel(at: CGPoint(x: dash.midX, y: dash.midY - rise), [255, 255, 255], "the drawn box's resting place \(when)", line: line)
        }
        try assertPixel(at: CGPoint(x: colour.midX, y: colour.midY), chip, "the colour box \(when)", line: line)
    }

    private func assertTile(_ expected: [Double], _ when: String, line: UInt = #line) throws {
        let tile = try box("tile")
        try assertPixel(at: CGPoint(x: tile.midX, y: tile.midY), expected, "the tile \(when)", line: line)
    }

    /// The mark sits in the mirrored box's top left corner, 10 points in; mirrored top to bottom, it shows in the
    /// bottom left. Its pixels are read where the box puts them, apart from where `layout` puts the mark.
    private func assertMark(flipped: Bool, _ when: String, line: UInt = #line) throws {
        let flip = try box("flip"), mark = try box("mark")
        XCTAssertEqual(mark.minX - flip.minX, 10, accuracy: 0.5, "the mark's left \(when)", line: line)
        XCTAssertEqual(flipped ? flip.maxY - mark.maxY : mark.minY - flip.minY, 10, accuracy: 0.5, "the mark's place \(when)", line: line)
        let top = CGPoint(x: flip.minX + 20, y: flip.minY + 20), bottom = CGPoint(x: flip.minX + 20, y: flip.maxY - 20)
        try assertPixel(at: flipped ? bottom : top, [255, 0, 0], "the mark \(when)", line: line)
        try assertPixel(at: flipped ? top : bottom, [255, 255, 255], "beside the mark \(when)", line: line)
    }
}

/// A layer with an animation a platform view paused, as one scrubbing its own interactive animation does, that counts
/// the writes to its opacity.
private final class PausedLayer: CALayer {
    private(set) var writes = 0

    override init() {
        super.init()
        frame = CGRect(x: 0, y: 0, width: 10, height: 10)
        let fade = CABasicAnimation(keyPath: "opacity")
        (fade.fromValue, fade.toValue, fade.duration, fade.fillMode) = (0.55, 0.55, 1, .both)
        (fade.speed, fade.isRemovedOnCompletion) = (0, false)
        add(fade, forKey: "fade")
    }

    override init(layer: Any) { super.init(layer: layer) }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override var opacity: Float {
        get { super.opacity }
        set { writes += 1; super.opacity = newValue }
    }
}

/// A layer that counts the reads of its animations, which a read of held motion makes first on each layer it visits.
private final class CountingLayer: CALayer {
    private(set) var visits = 0

    override init() { super.init() }
    override init(layer: Any) { super.init(layer: layer) }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func animationKeys() -> [String]? {
        visits += 1
        return super.animationKeys()
    }
}
#endif
