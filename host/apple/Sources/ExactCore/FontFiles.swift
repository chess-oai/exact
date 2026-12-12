// A declared face's file as Core Text takes it (LLP 1019 D5): the face's
// descriptors, and the process-wide registration of the file that holds it.
import CExact
import CoreText
import Foundation

/// CoreText's process-wide registration, once per URL, never undone.
package enum FontRegistry {
    nonisolated(unsafe) private static var registered: Set<URL> = []
    /// The painter and the measurer each register the catalog they install.
    private static let lock = NSLock()

    package static func isRegistered(_ url: URL) -> Bool {
        lock.lock(); defer { lock.unlock() }
        return registered.contains(url)
    }

    package static func register(_ url: URL) -> Bool {
        lock.lock(); defer { lock.unlock() }
        if registered.contains(url) { return true }
        var error: Unmanaged<CFError>?
        let ok = CTFontManagerRegisterFontsForURL(url as CFURL, .process, &error)
        if ok { registered.insert(url); return true }
        // A dev reload may repeat the URL; another installed or prior-plan
        // file may own the same PostScript name. In both cases the URL's own
        // descriptor still binds this plan to its exact bytes.
        if let e = error?.takeRetainedValue() as Error? {
            let ns = e as NSError
            let tolerated = ns.domain == kCTFontManagerErrorDomain as String
                && (ns.code == CTFontManagerError.alreadyRegistered.rawValue
                    || ns.code == CTFontManagerError.duplicatedName.rawValue)
            if tolerated { registered.insert(url) }
            return tolerated
        }
        return false
    }
}

extension TextEngine {
    /// A declared face's descriptors: from its bundled file, else its bytes.
    /// A WOFF2 file's are the font it compresses (LLP 1019 D5), which the
    /// decoder every native host uses decodes, since Core Text documents only
    /// TrueType and OpenType. `fromFile` is false for those: no file holds
    /// that font, so there is none to register.
    func descriptors(_ source: String) -> (descriptors: [CTFontDescriptor], fromFile: Bool)? {
        let file = bundled(source)
        guard let bytes = file.flatMap({ try? Data(contentsOf: $0, options: .alwaysMapped) }) ?? read(source) else {
            return nil
        }
        if bytes.starts(with: Self.woff2Signature) {
            guard let font = Self.decodedWOFF2(bytes, source: source),
                  let made = CTFontManagerCreateFontDescriptorsFromData(font as CFData) as? [CTFontDescriptor] else {
                return nil
            }
            return (made, false)
        }
        let made = file.map { CTFontManagerCreateFontDescriptorsFromURL($0 as CFURL) }
            ?? CTFontManagerCreateFontDescriptorsFromData(bytes as CFData)
        return (made as? [CTFontDescriptor]).map { ($0, true) }
    }

    private static let woff2Signature = Data("wOF2".utf8)

    /// The font a WOFF2 file compresses; nil, saying why, for a file that
    /// does not decode. The decoder lends its answer for one call, which
    /// copies it, so no buffer changes owner across the ABI.
    private static func decodedWOFF2(_ bytes: Data, source: String) -> Data? {
        var answer = Data()
        let decoded = bytes.withUnsafeBytes { woff2 in
            withUnsafeMutablePointer(to: &answer) { slot in
                exact_font_sfnt(woff2.bindMemory(to: UInt8.self).baseAddress, woff2.count, slot) { ctx, bytes, count in
                    guard let ctx, let bytes else { return }
                    ctx.assumingMemoryBound(to: Data.self).pointee = Data(bytes: bytes, count: count)
                }
            }
        }
        guard decoded == 1 else {
            fputs("[Fonts] font source `\(source)` is refused: \(String(decoding: answer, as: UTF8.self))\n", stderr)
            return nil
        }
        return answer
    }
}
