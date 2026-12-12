#if os(iOS)
import Metal
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactSurfaces

private final class CanvasCaptureWindow: UIWindow {
    var beforeDrawing: (() -> Void)?

    override func drawHierarchy(in rect: CGRect, afterScreenUpdates afterUpdates: Bool) -> Bool {
        beforeDrawing?()
        return super.drawHierarchy(in: rect, afterScreenUpdates: afterUpdates)
    }
}

/// An agent's screenshot shows each GPU canvas once, as the frame it presented:
/// a translucent Display P3 canvas over white is the colour of a view painted
/// that colour beside it. UIKit and Metal, so a simulator runs it:
///   bun host/apple/build.mjs --test --ios --only AgentCanvasCaptureIOSTests
final class AgentCanvasCaptureIOSTests: XCTestCase {
    override class func setUp() { super.setUp(); ExactSurfaces.install() }

    func testPageAndWindowCompositeThePresentedCanvasOnce() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "drawHierarchy composites a presented Metal frame only in a window a scene holds")
        }
        guard let device = MTLCreateSystemDefaultDevice() else { throw missing("Metal", "the canvas presents a frame to its layer") }
        let session = ExactApp.shared.makeSession(label: "agent-canvas-capture")
        defer { session.destroy() }
        let window = CanvasCaptureWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 300, height: 240)
        let root = UIViewController()
        window.rootViewController = root
        let p = session.presenter
        p.viewport.frame = CGRect(x: 0, y: 100, width: 300, height: 60)
        root.view.addSubview(p.viewport)
        window.makeKeyAndVisible()
        let p3: [String: Any] = ["cs": [["s": "display-p3", "v": [0.6, 0.4, 0.3, 0.5]]]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["background_color": [255, 255, 255, 255]]],
            ["op": "create", "id": 2, "kind": "canvas"],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "p3-sibling"], "style": ["background_color": p3]],
            ["op": "create", "id": 4, "kind": "canvas"],
            ["op": "create", "id": 5, "kind": "canvas"],
            ["op": "create", "id": 6, "kind": "canvas", "style": ["background_color": [0, 0, 255, 255], "background_clip": "padding-box"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 60],
        ] + (2...6).map { ["op": "frame", "id": $0, "x": ($0 - 2) * 60, "y": 0, "w": 60, "h": 60] }))
        window.layoutIfNeeded()
        let layers = try [2, 4, 5, 6].map { (id: UInt32) in
            let canvas = try XCTUnwrap(p.views[id])
            let entry = CanvasesHost.Entry(view: canvas, name: "capture", values: Data("[]".utf8))
            entry.id = id
            entry.module = module(id: id)
            session.surfaceHost.entries[id] = entry
            return try XCTUnwrap(canvas.metal?.metalLayer)
        }
        // A layer the pool reuses starts hidden.
        layers.forEach { $0.isHidden = false }
        try present(on: layers[0], device: device)
        // A pooled layer is hidden until its canvas's first frame is with the compositor. An agent's drive
        // renders that frame without a drawable, so the picture shows it, and the layer stays hidden.
        layers[1].isHidden = true
        let agent = Agent(session: session)
        let path = FileManager.default.temporaryDirectory.appendingPathComponent("agent-canvas-\(UUID().uuidString).png")
        defer { try? FileManager.default.removeItem(at: path) }

        let swatches = try (2...6).map { try XCTUnwrap(p.views[UInt32($0)]) }
        for wholeWindow in [false, true] {
            let kind = wholeWindow ? "window" : "page"
            let hiddenBefore = layers.map(\.isHidden), siblingsBefore = layers.map { $0.superlayer?.sublayers }
            var hiddenDuring: [Bool]?
            window.beforeDrawing = { hiddenDuring = layers.map(\.isHidden) }
            // A redraw pending at the capture paints a canvas as it does outside one, with no readback.
            swatches[0].setNeedsDisplay(); swatches[4].setNeedsDisplay()
            // A resize whose layout is pending: the picture has the canvas's new box.
            if wholeWindow { p.apply(wireBatch([["op": "frame", "id": 2, "x": 0, "y": 0, "w": 60, "h": 30]])) }
            let reply = agent.screenshot(["path": path.path, "window": wholeWindow, "skipMotion": true])
            window.beforeDrawing = nil
            XCTAssertEqual(reply["screenshot"] as? String, path.path, "\(reply)")
            XCTAssertEqual(reply["window"] as? Bool == true, wholeWindow)
            XCTAssertEqual(layers.map(\.isHidden), hiddenBefore, "\(kind) restores the Metal layers")
            XCTAssertEqual(layers.map { $0.superlayer?.sublayers }, siblingsBefore, "\(kind) removes its picture layers")
            XCTAssertTrue(swatches[4].boxDrawn, "the last canvas's node draws its own box")
            XCTAssertNil(swatches[0].layer.contents, "\(kind) leaves a canvas's node nothing to draw")
            if wholeWindow { XCTAssertEqual(hiddenDuring, [true, true, true, true], "drawHierarchy sees only the canvas pictures") }

            let image = try XCTUnwrap(UIImage(contentsOfFile: path.path)?.cgImage)
            let scale = try XCTUnwrap(reply["scale"] as? Double)
            let captureView = wholeWindow ? window : p.documentHost
            let colors = try swatches.map { swatch in
                let center = swatch.convert(CGPoint(x: swatch.bounds.midX, y: swatch.bounds.midY), to: captureView)
                return try pixel(in: image, x: Int(center.x * scale), y: Int(center.y * scale))
            }
            assertRGB(colors[0], colors[1], "\(kind) Display P3 canvas vs sibling")
            // The simulator display's value for this canvas over white (iOS 27.2).
            assertRGB(colors[0], [208, 177, 162], "\(kind) Display P3 canvas")
            if wholeWindow {
                let below = swatches[0].convert(CGPoint(x: 30, y: 45), to: captureView)
                XCTAssertEqual(try pixel(in: image, x: Int(below.x * scale), y: Int(below.y * scale)), [255, 255, 255], "the picture ends where the resized canvas does")
            }
            XCTAssertEqual(colors[2], [17, 91, 203], "\(kind) opaque sample")
            assertRGB(colors[3], [255, 127, 127], "\(kind) sRGB readback")
            assertRGB(colors[4], [128, 0, 127], "\(kind) canvas over its drawn box")
        }
    }

    /// Capturing a subtree holding a nested canvas whose own node draws its box (`boxDrawn`,
    /// e.g. `background-clip: padding-box`) composites the canvas readback over the box fill
    /// on both the CPU (`Capture.draw`) and GPU (`Shadow.render`) capture paths, with or without `clipBox`.
    func testNestedCanvasCaptureCompositesReadbackOverBoxDrawnFillOnCpuAndGpu() throws {
        let session = ExactApp.shared.makeSession(label: "nested-canvas-box-drawn")
        defer { session.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 120, height: 120))
        let p = session.presenter
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        let paddedBlue: [String: Any] = [
            "background_color": [0, 0, 255, 255],
            "background_clip": "padding-box",
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["background_color": [255, 255, 255, 255]]],
            ["op": "create", "id": 6, "kind": "canvas", "style": paddedBlue],
            ["op": "children", "id": 1, "ids": [6]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 120.0, "h": 120.0],
            ["op": "frame", "id": 6, "x": 10.0, "y": 10.0, "w": 60.0, "h": 60.0],
        ]))
        let root = try XCTUnwrap(p.views[1])
        let canvas = try XCTUnwrap(p.views[6])
        let entry = CanvasesHost.Entry(view: canvas, name: "nested", values: Data("[]".utf8))
        entry.id = 6
        entry.module = module(id: 6)
        session.surfaceHost.entries[6] = entry
        window.layoutIfNeeded()
        canvas.layer.displayIfNeeded()
        XCTAssertTrue(canvas.boxDrawn, "background-clip: padding-box draws its fill in draw(_:)")

        func sample(_ bitmap: Bitmap) throws -> [Int] {
            let bytes = try XCTUnwrap(bitmap.bytes).assumingMemoryBound(to: UInt8.self)
            let offset = 40 * bitmap.bytesPerRow + 40 * 4
            return [Int(bytes[offset]), Int(bytes[offset + 1]), Int(bytes[offset + 2])]
        }

        // CPU capture path: readback composites over blue boxDrawn fill -> (128, 0, 127).
        let cpu = try XCTUnwrap(Bitmap.blank(width: 120, height: 120))
        Capture.draw(root, scale: 1, into: cpu)
        assertRGB(try sample(cpu), [128, 0, 127], "CPU capture composites readback over boxDrawn fill")

        // GPU capture path (`Shadow.render`) without clipBox, right after a CPU capture too.
        if let shadow = Shadow.shared {
            let gpu = try XCTUnwrap(Bitmap.blank(width: 120, height: 120))
            XCTAssertTrue(shadow.render(root, scale: 1, into: gpu))
            assertRGB(try sample(gpu), [128, 0, 127], "GPU capture composites readback over boxDrawn fill without clipBox")

            // With an outer shadow (`clipBox != nil`), readback still composites over the boxDrawn fill.
            var shadowed = paddedBlue
            shadowed["overflow_x"] = "hidden"
            shadowed["overflow_y"] = "hidden"
            shadowed["box_shadow"] = [["o": [0, 2], "b": 4, "s": 0, "c": [0, 0, 0, 80]]]
            p.apply(wireBatch([["op": "style", "id": 6, "style": shadowed]]))
            window.layoutIfNeeded()
            canvas.layer.displayIfNeeded()
            XCTAssertNotNil(canvas.clipBox)
            let gpuClipped = try XCTUnwrap(Bitmap.blank(width: 120, height: 120))
            XCTAssertTrue(shadow.render(root, scale: 1, into: gpuClipped))
            assertRGB(try sample(gpuClipped), [128, 0, 127], "GPU capture composites readback over boxDrawn fill with clipBox")
        }
    }

    private func assertRGB(_ actual: [Int], _ expected: [Int], _ label: String, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(zip(actual, expected).allSatisfy { abs($0.0 - $0.1) <= 1 },
                      "\(label): got \(actual), expected \(expected) within one level", file: file, line: line)
    }

    private func pixel(in image: CGImage, x: Int, y: Int) throws -> [Int] {
        let pixel = try XCTUnwrap(image.cropping(to: CGRect(x: x, y: y, width: 1, height: 1)))
        let bitmap = try XCTUnwrap(Bitmap.blank(width: 1, height: 1))
        bitmap.context.draw(pixel, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        let bytes = try XCTUnwrap(bitmap.bytes).assumingMemoryBound(to: UInt8.self)
        return (0..<3).map { Int(bytes[$0]) }
    }

    private func present(on layer: CAMetalLayer, device: MTLDevice) throws {
        layer.device = device
        layer.pixelFormat = .bgra8Unorm
        layer.colorspace = CGColorSpace(name: CGColorSpace.displayP3)
        layer.isOpaque = false
        layer.drawableSize = CGSize(width: layer.bounds.width * layer.contentsScale, height: layer.bounds.height * layer.contentsScale)
        layer.isHidden = false
        let drawable = try XCTUnwrap(layer.nextDrawable())
        let queue = try XCTUnwrap(device.makeCommandQueue())
        let buffer = try XCTUnwrap(queue.makeCommandBuffer())
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = drawable.texture
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].storeAction = .store
        pass.colorAttachments[0].clearColor = MTLClearColorMake(0.3, 0.2, 0.15, 0.5)
        let encoder = try XCTUnwrap(buffer.makeRenderCommandEncoder(descriptor: pass))
        encoder.endEncoding()
        buffer.present(drawable)
        buffer.commit()
        buffer.waitUntilCompleted()
        XCTAssertEqual(buffer.status, .completed, "\(String(describing: buffer.error))")
        CATransaction.flush()
    }

    private static let p3 = Data([77, 51, 38, 128]) as NSData
    private static let opaque = Data([17, 91, 203, 0]) as NSData
    private static let red = Data([128, 0, 0, 128]) as NSData

    private func module(id: UInt32) -> GpuModule {
        let out: GpuModule.ErrorPtrFn?
        switch id {
        case 2: out = { AgentCanvasCaptureIOSTests.p3.bytes.assumingMemoryBound(to: UInt8.self) }
        case 4: out = { AgentCanvasCaptureIOSTests.opaque.bytes.assumingMemoryBound(to: UInt8.self) }
        case 6: out = { AgentCanvasCaptureIOSTests.red.bytes.assumingMemoryBound(to: UInt8.self) }
        default: out = nil
        }
        let module = GpuModule(create: { _, _, _, _, _ in 0 }, bind: { _, _, _ in 0 },
            render: { _, _, _, _, _ in 0 }, dirty: { _ in 0 }, destroy: { _ in },
            texture: { _, _, _, _, _ in 0 }, textureMetal: nil, sync: nil,
            childrenMode: { _ in 0 }, readback: { id, _, _, _, _, bytes, length in
                guard let bytes else { return 1 }
                let color: [UInt8] = id == 2 ? [0, 255, 0, 255] : id == 4 ? [17, 91, 203, 255] : [128, 0, 0, 128]
                for offset in stride(from: 0, to: length, by: 4) {
                    for channel in 0..<4 { bytes[offset + channel] = color[channel] }
                }
                return 0
            }, child: { _, _, _, _, _, _, _, _, _, _, _, _ in 0 }, childrenCount: { _, _ in 0 }, placement: { _, _, _, _ in 0 },
            shader: nil, validateShader: nil, clearShaders: nil, errorLen: { 0 }, errorPtr: { nil },
            wantsInput: nil, input: nil, messages: nil, published: nil, agent: nil, outPtr: out)
        module.sampleFrame = { id, size in
            guard id != 5 else { return 0 }
            size[0] = 1; size[1] = 1
            size[2] = id == 2 ? 2 : id == 4 ? 4 : 0
            return 4
        }
        return module
    }
}
#endif
