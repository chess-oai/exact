#if os(iOS)
@testable import ExactKit
import CoreGraphics
import CoreImage
import UIKit
import XCTest

/// An image mirror's blurs (`MirrorBlurs`, `MirrorBlurStore`): each level blurs by its sigma though it is made from the
/// level before, and a picture keeps drawing its blurs while those for another size or decode are made off the main
/// thread.
final class MirrorBlurIOSTests: XCTestCase {
    /// A picture `width` pixels wide, black on its left half and white on its right
    private func edge(width: Int = 400, height: Int = 400, space: CGColorSpace = CGColorSpace(name: CGColorSpace.sRGB)!) -> CGImage {
        let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                space: space, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
        context.setFillColor(gray: 0, alpha: 1); context.fill(CGRect(x: 0, y: 0, width: width / 2, height: height))
        context.setFillColor(gray: 1, alpha: 1); context.fill(CGRect(x: width / 2, y: 0, width: width - width / 2, height: height))
        return context.makeImage()!
    }

    private func rgba(_ image: CGImage, space: CGColorSpace) -> [UInt8] {
        let width = image.width, height = image.height
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        bytes.withUnsafeMutableBytes { pixels in
            let context = CGContext(data: pixels.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                    space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        }
        return bytes
    }

    /// The distance over which the image's middle row rises from 10% to 90% white, in the source's pixels
    private func rise(_ image: CGImage, bytes: [UInt8], sourceWidth: Int) -> CGFloat {
        let width = image.width, height = image.height
        let row = (0..<width).map { CGFloat(bytes[((height / 2) * width + $0) * 4]) / 255 }
        let (dark, light) = (row.min() ?? 0, row.max() ?? 1)
        func crossing(_ level: CGFloat) -> CGFloat {
            guard let i = row.indices.dropFirst().first(where: { row[$0] >= level }) else { return CGFloat(width) }
            let (a, b) = (row[i - 1], row[i])
            return CGFloat(i - 1) + (b > a ? (level - a) / (b - a) : 0)
        }
        return (crossing(dark + 0.9 * (light - dark)) - crossing(dark + 0.1 * (light - dark))) * CGFloat(sourceWidth) / CGFloat(width)
    }

    func testEachOpaqueLevelMatchesCoreImageAndBlursByItsSigma() throws {
        let space = CGColorSpace(name: CGColorSpace.displayP3)!
        let source = edge(space: space), sigmas: [CGFloat] = [2, 5, 12, 30]
        let made = MirrorBlurs(MirrorBlurs.Key(source: source, load: 1, sigmas: sigmas))
        XCTAssertEqual(made.images.map(\.width), [400, 320, 134, 54])
        XCTAssertEqual(made.images.map(\.height), [400, 320, 134, 54])
        let reference = try coreImageLevels(source, sigmas: sigmas)
        XCTAssertEqual(made.images.map(\.width), reference.map(\.width))
        XCTAssertEqual(made.images.map(\.height), reference.map(\.height))
        for (index, (image, sigma)) in zip(made.images, sigmas).enumerated() {
            XCTAssertEqual(image.colorSpace, space)
            let bytes = rgba(image, space: space)
            // A Gaussian blur rises from 10% to 90% over 2.563 sigmas
            XCTAssertEqual(rise(image, bytes: bytes, sourceWidth: source.width), 2.563 * sigma, accuracy: 0.2 * 2.563 * sigma, "the level of sigma \(sigma)")
            let middle = (image.height / 2 * image.width + image.width / 2) * 4
            let average = (Double(bytes[middle - 4]) + Double(bytes[middle])) / 2
            XCTAssertEqual(average, 127.5, accuracy: 8, "the blur averages encoded values in Display P3")
            XCTAssertTrue(stride(from: 3, to: bytes.count, by: 4).allSatisfy { bytes[$0] == 255 }, "the edges of every level stay opaque")
            let expected = rgba(reference[index], space: space)
            // Compare the step at the centre, clear of the fractional outer edge dimmed by Core Image
            let rowStart = image.width * (image.height / 2) * 4
            let differences = (image.width / 4..<(3 * image.width / 4)).map { x in
                let offset = rowStart + x * 4
                return abs(Double(bytes[offset]) - Double(expected[offset]))
            }
            XCTAssertLessThanOrEqual(differences.max() ?? 255, 20, "the level of sigma \(sigma) follows Core Image's edge")

        }
    }

    func testTranslucentDeepAndHDRPicturesUseCoreImageForEveryLevel() throws {
        let space = CGColorSpace(name: CGColorSpace.displayP3)!
        let width = 96, height = 64
        let translucent = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                                  space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        translucent.setFillColor(red: 1, green: 0.2, blue: 0, alpha: 0.6)
        translucent.fill(CGRect(x: 0, y: 0, width: width / 2, height: height))
        let tinted = try XCTUnwrap(translucent.makeImage())

        let bitmap = CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue | CGBitmapInfo.byteOrder16Little.rawValue)
        let ramp = (0..<width).flatMap { x -> [UInt16] in [UInt16(x * 650), 16_500, 20_000, .max] }
        let pixels = (0..<height).flatMap { _ in ramp }
        let provider = try XCTUnwrap(CGDataProvider(data: pixels.withUnsafeBytes { Data($0) } as CFData))
        let deep = try XCTUnwrap(CGImage(width: width, height: height, bitsPerComponent: 16, bitsPerPixel: 64, bytesPerRow: width * 8,
                                        space: space, bitmapInfo: bitmap, provider: provider, decode: nil,
                                        shouldInterpolate: false, intent: .defaultIntent))

        let pq = try XCTUnwrap(CGColorSpace(name: CGColorSpace.itur_2100_PQ))
        let encodedRow = (0..<width).flatMap { x -> [UInt8] in [UInt8(x * 2), 95, 125, .max] }
        let encoded = Data((0..<height).flatMap { _ in encodedRow })
        let hdrProvider = try XCTUnwrap(CGDataProvider(data: encoded as CFData))
        let hdrBitmap = CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue)
        let hdr = try XCTUnwrap(CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4,
                                       space: pq, bitmapInfo: hdrBitmap, provider: hdrProvider, decode: nil,
                                       shouldInterpolate: false, intent: .defaultIntent))

        let sigmas: [CGFloat] = [2, 5, 12, 30]
        for source in [tinted, deep, hdr] {
            let expected = try coreImageLevels(source, sigmas: sigmas)
            let actual = MirrorBlurs(.init(source: source, load: 1, sigmas: sigmas)).images
            XCTAssertEqual(actual.count, sigmas.count)
            for (image, reference) in zip(actual, expected) {
                XCTAssertEqual(image.width, reference.width)
                XCTAssertEqual(image.height, reference.height)
                XCTAssertEqual(image.colorSpace, reference.colorSpace)
                XCTAssertEqual(rgba(image, space: space), rgba(reference, space: space),
                               "the \(source.bitsPerComponent)-bit source uses Core Image")
            }
        }
    }

    func testAPictureKeepsItsBlursWhileThoseForAnotherSizeOrDecodeAreMadeOffTheMainThread() {
        let store = MirrorBlurStore(), first = edge(), sigmas: [CGFloat] = [2, 5, 12, 30]
        var landed: [[CGImage]] = []
        store.landed = { landed.append($0) }
        let made = store.images(MirrorBlurs.Key(source: first, load: 1, sigmas: sigmas))
        XCTAssertEqual(made.count, sigmas.count, "a picture with no blurs is blurred at once")
        XCTAssertTrue(zip(store.images(MirrorBlurs.Key(source: first, load: 1, sigmas: sigmas.map { $0 * 1.2 })), made).allSatisfy { $0 === $1 },
                      "blurs within a quarter of those asked for stand")
        // Shown at half the size: the blurs stand at once, and those for the new size land
        let doubled = sigmas.map { $0 * 2 }
        XCTAssertTrue(zip(store.images(MirrorBlurs.Key(source: first, load: 1, sigmas: doubled)), made).allSatisfy { $0 === $1 })
        // Decoded again before those land: the latest is what lands last
        let again = edge(width: 300), latest = MirrorBlurs.Key(source: again, load: 1, sigmas: doubled)
        XCTAssertTrue(zip(store.images(latest), made).allSatisfy { $0 === $1 })
        // The blurs for the first decode at the new size may land first, then the latest decode's are made
        let width = MirrorBlurs(latest).images.first?.width
        waitFor("the store serves the latest decode's blurs", cap: 10) { store.images(latest).first?.width == width }
        XCTAssertEqual(landed.last?.first?.width, width, "what landed last is the latest decode's, at its size")
        // Another load is another picture: blurred at once, never drawn from the last one's blurs
        let other = store.images(MirrorBlurs.Key(source: edge(), load: 2, sigmas: sigmas))
        XCTAssertFalse(other.contains { image in landed.last?.contains { $0 === image } == true })
    }

    private func coreImageLevels(_ source: CGImage, sigmas: [CGFloat]) throws -> [CGImage] {
        let context = CIContext(options: [.cacheIntermediates: false, .workingColorSpace: NSNull(), .outputColorSpace: NSNull()])
        var from = source, previousScale: CGFloat = 1, previousSigma: CGFloat = 0
        return try sigmas.map { sigma in
            let scale = min(previousScale, 4 / sigma)
            let radius = (sigma * sigma - previousSigma * previousSigma).squareRoot() * scale
            let ratio = scale / previousScale
            var input = CIImage(cgImage: from)
            if ratio < 1 { input = input.transformed(by: CGAffineTransform(scaleX: ratio, y: ratio)) }
            let extent = input.extent.integral
            let output = input.clampedToExtent().applyingGaussianBlur(sigma: radius).cropped(to: extent)
            let image = try XCTUnwrap(context.createCGImage(output, from: extent, format: .RGBA8, colorSpace: source.colorSpace))
            (from, previousScale, previousSigma) = (image, scale, sigma)
            return image
        }
    }
}
#endif
