// @ref LLP 1069.011.001 D11: cached real UIKit height-for-width before publication.
#if os(iOS) || os(tvOS)
import UIKit
import CExact

final class ButtonMeasureCache: @unchecked Sendable {
    struct Key: Hashable {
        let face: Data
        let widthKind: UInt8
        let width: Float
        let traits: FieldChromeCache.Traits
    }
    private let lock = NSLock()
    private var traits = UITraitCollection.current
    private weak var surface: UIView?
    /// Each title, offer and kind at the current traits, within a budget: a
    /// session's history of faces is not kept.
    private var entries = RecentMeasures<Key, ExactButtonMeasure>(entries: 256, bytes: 128 << 10) { key, _ in key.face.count }
    private(set) var misses = 0
    var retained: (entries: Int, bytes: Int) {
        lock.lock(); defer { lock.unlock() }
        let (a, b) = (entries.retained, numerals.retained)
        return (a.entries + b.entries, a.bytes + b.bytes)
    }
    @discardableResult
    func configure(_ next: UITraitCollection, in surface: UIView) -> Bool {
        precondition(Thread.isMainThread)
        lock.lock(); defer { lock.unlock() }
        let changed = FieldChromeCache.Traits(next) != FieldChromeCache.Traits(traits)
        traits = next
        self.surface = surface
        // Measurements at the old traits answer no key from now on.
        if changed { entries.removeAll(); numerals.removeAll() }
        return changed
    }
    /// Read UIKit's configured title font, including buttonSize and current traits.
    func font(_ kind: UInt8) -> UIFont {
        precondition(Thread.isMainThread)
        let container = UIView(); container.isHidden = true
        surface?.addSubview(container); defer { container.removeFromSuperview() }
        container.traitOverrides.preferredContentSizeCategory = traits.preferredContentSizeCategory
        container.traitOverrides.legibilityWeight = traits.legibilityWeight
        var config = UIButton.Configuration.bordered(); config.title = "Title"
        let sizes: [UIButton.Configuration.Size] = [.mini, .small, .medium, .large]
        config.buttonSize = sizes[Int(kind) - 1]
        let button = UIButton(configuration: config); container.addSubview(button)
        button.updateTraitsIfNeeded(); button.layoutIfNeeded()
        return button.titleLabel!.font
    }
    /// A miss is measured on main before it is answered, so the first layout
    /// with a button of a new face, offer or traits is already exact. Only
    /// when the traits change between the key and the measurement is the
    /// answer provisional, and the host lays out again under the new key.
    func answer(face data: Data, widthKind: UInt8, width: Float) -> ExactButtonMeasure {
        lock.lock()
        let key = Key(face: data, widthKind: widthKind, width: width, traits: .init(traits))
        if let exact = entries.value(key) { lock.unlock(); return exact }
        let numeral = Self.numeral(data).map { (key: Key(face: $0.face, widthKind: widthKind, width: 0, traits: key.traits), title: $0.title) }
        let known = numeral.flatMap { numerals.value($0.key) }
        // A count's answer comes from its face's reference each time, so
        // the counts a feed shows are not each kept.
        if let numeral, let known, let measured = known.answer(numeral.title, widthKind: widthKind, width: width) {
            lock.unlock()
            return measured
        }
        let needsNumeral = numeral != nil && known == nil
        misses += 1
        lock.unlock()
        return Owner.shared.callMain {
            lock.lock(); let current = traits; lock.unlock()
            let now = Key(face: data, widthKind: widthKind, width: width, traits: .init(current))
            let face = ButtonFace(json: data)
            var title: NSAttributedString?
            var measured = measure(face, widthKind: widthKind, width: CGFloat(width), traits: current, probe: data, title: &title)
            var reference: Numeral?
            // A count above or below a symbol or image makes the button as wide as the wider of the two, so the count's
            // own width change does not tell the button's: that face is measured whole each time
            let stacked = ["top", "bottom"].contains(face.placement) && (face.symbol != nil || face.image != nil || face.raster)
            if needsNumeral, now == key, !stacked {
                // A count can wrap inside its digits. Its reference must fit
                // unconstrained, including the button's insets, symbol and gap.
                // Keep definite-offer rounding; intrinsic widths add a pixel.
                let unwrapped = widthKind == 0
                    ? measure(face, widthKind: 0, width: .greatestFiniteMagnitude, traits: current, probe: data, title: &title)
                    : measured
                if let title {
                    reference = Numeral(unwrapped, title: title, scale: max(1, current.displayScale),
                                        whiteSpace: face.rows.title["white_space"]?.string, widthKind: widthKind)
                }
            }
            lock.lock()
            entries.insert(now, measured)
            if let numeral, let reference { numerals.insert(numeral.key, reference) }
            lock.unlock()
            measured.provisional = now == key ? 0 : 1
            return measured
        }
    }

    /// A button whose title carries a count (e.g. `"3"`, `"♥ 42"`, `"12 replies"`)
    /// measured once for its skeleton: another count with the same single-line
    /// height (and wrap height for min-content) shifts width by the ink delta
    /// off the main thread, avoiding a main-thread `UIButton` probe per count.
    private final class Numeral {
        struct TitleMetrics {
            var full: (width: CGFloat, height: CGFloat)
            var minRun: CGFloat?
            var minHeight: CGFloat?
        }
        let measured: ExactButtonMeasure
        let title: NSAttributedString
        let scale: CGFloat
        let whiteSpace: String?
        let ink: CGFloat
        let refHeight: CGFloat
        let refRunInk: CGFloat
        let refMinHeight: CGFloat
        private var cachedTitles: [String: TitleMetrics] = [:]
        init(_ measured: ExactButtonMeasure, title: NSAttributedString, scale: CGFloat, whiteSpace: String?, widthKind: UInt8) {
            self.measured = measured; self.title = title; self.scale = scale; self.whiteSpace = whiteSpace
            let full = Self.rect(title, scale: scale)
            ink = full.width; refHeight = full.height
            if widthKind == 1 {
                let runInfo = Self.widestRunInk(title.string, template: title, whiteSpace: whiteSpace, scale: scale, fullWidth: full.width)
                refRunInk = runInfo.width
                refMinHeight = (runInfo.singleRun && full.width >= 1) ? full.height : Self.rect(title, width: max(1, refRunInk), scale: scale).height
            } else {
                refRunInk = ink; refMinHeight = refHeight
            }
        }
        static func rect(_ title: NSAttributedString, width: CGFloat = .greatestFiniteMagnitude, scale: CGFloat) -> (width: CGFloat, height: CGFloat) {
            let box = title.boundingRect(with: CGSize(width: width, height: .greatestFiniteMagnitude),
                                         options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil)
            return (ceil(box.width * scale) / scale, ceil(box.height * scale) / scale)
        }
        static func widestRunInk(_ text: String, template: NSAttributedString, whiteSpace: String?, scale: CGFloat, fullWidth: CGFloat? = nil) -> (width: CGFloat, singleRun: Bool) {
            var scratch: NSMutableAttributedString?
            var best: CGFloat = 0
            var count = 0
            var onlyWhole = false
            _ = TextEngine.widestButtonRun(text, whiteSpace: whiteSpace) { run in
                count += 1
                if count == 1, let fullWidth, run == text {
                    onlyWhole = true
                    best = fullWidth
                    return fullWidth
                }
                onlyWhole = false
                let s = scratch ?? NSMutableAttributedString(attributedString: template)
                scratch = s
                s.replaceCharacters(in: NSRange(location: 0, length: s.length), with: run)
                let w = Self.rect(s, scale: scale).width
                if w > best { best = w }
                return w
            }
            return (best, onlyWhole && count == 1)
        }
        func answer(_ text: String, widthKind: UInt8, width: Float) -> ExactButtonMeasure? {
            guard title.length > 0 else { return nil }
            var metrics = cachedTitles[text]
            var other: NSMutableAttributedString?
            let full: (width: CGFloat, height: CGFloat)
            if let existing = metrics {
                full = existing.full
            } else {
                let built = NSMutableAttributedString(attributedString: title)
                built.replaceCharacters(in: NSRange(location: 0, length: built.length), with: text)
                other = built
                full = Self.rect(built, scale: scale)
                metrics = TitleMetrics(full: full)
            }
            guard full.height == refHeight else {
                if cachedTitles.count >= 512 { cachedTitles.removeAll(keepingCapacity: true) }
                cachedTitles[text] = metrics
                return nil
            }
            var result = measured
            if widthKind == 1 {
                let otherRun: CGFloat
                let otherMinHeight: CGFloat
                if let cachedRun = metrics?.minRun, let cachedMinH = metrics?.minHeight {
                    otherRun = cachedRun; otherMinHeight = cachedMinH
                } else {
                    let runInfo = Self.widestRunInk(text, template: title, whiteSpace: whiteSpace, scale: scale, fullWidth: full.width)
                    otherRun = runInfo.width
                    if runInfo.singleRun && full.width >= 1 {
                        otherMinHeight = full.height
                    } else {
                        let built = other ?? {
                            let s = NSMutableAttributedString(attributedString: title)
                            s.replaceCharacters(in: NSRange(location: 0, length: s.length), with: text)
                            return s
                        }()
                        otherMinHeight = Self.rect(built, width: max(1, otherRun), scale: scale).height
                    }
                    metrics?.minRun = otherRun; metrics?.minHeight = otherMinHeight
                }
                if cachedTitles.count >= 512 { cachedTitles.removeAll(keepingCapacity: true) }
                cachedTitles[text] = metrics
                guard otherMinHeight == refMinHeight else { return nil }
                result.width += Float(otherRun - refRunInk)
                return result
            }
            if cachedTitles.count >= 512 { cachedTitles.removeAll(keepingCapacity: true) }
            cachedTitles[text] = metrics
            result.width += Float(full.width - ink)
            // A definite offer it would not fit is measured, wrapped or not.
            if widthKind == 0 && result.width > width { return nil }
            return result
        }
    }
    private var numerals = RecentMeasures<Key, Numeral>(entries: 64, bytes: 32 << 10) { key, numeral in
        key.face.count + numeral.title.length * 2
    }
    private static func collapseDigits(_ title: String) -> String {
        var skeleton = ""
        skeleton.reserveCapacity(title.count)
        var i = title.startIndex
        while i < title.endIndex {
            let c = title[i]
            if c.isASCIIDigit || c == "," || c == "." {
                var j = title.index(after: i)
                var hasDigit = c.isASCIIDigit
                while j < title.endIndex {
                    let next = title[j]
                    if next.isASCIIDigit { hasDigit = true; j = title.index(after: j) }
                    else if next == "," || next == "." { j = title.index(after: j) }
                    else { break }
                }
                if hasDigit { skeleton.append("#") } else { skeleton.append(contentsOf: title[i..<j]) }
                i = j
            } else {
                skeleton.append(c)
                i = title.index(after: i)
            }
        }
        return skeleton
    }
    /// Fast UTF-8 scan of a flat/nested JSON object to extract `"title"`, drop `"label"`,
    /// verify `"subtitle"` is empty/absent, collapse digits in `"title"`, and emit
    /// key-sorted UTF-8 bytes without `JSONSerialization` / `CFSortIndexes`. Returns
    /// `.fallback` if an escape appears in `"title"` or `"subtitle"`.
    private enum FastNumeral { case hit(Data, String), miss, fallback }
    private static func numeralFast(_ data: Data) -> FastNumeral {
        let n = data.count
        guard n >= 12 else { return .miss }
        return data.withUnsafeBytes { raw -> FastNumeral in
            guard let ptr = raw.bindMemory(to: UInt8.self).baseAddress else { return .miss }
            var i = 0
            func skipWS() { while i < n && (ptr[i] == 32 || ptr[i] == 9 || ptr[i] == 10 || ptr[i] == 13) { i += 1 } }
            func scanString() -> (start: Int, end: Int, escaped: Bool)? {
                guard i < n && ptr[i] == 34 else { return nil }
                i += 1
                let start = i
                var escaped = false
                while i < n {
                    let b = ptr[i]
                    if b == 92 { escaped = true; i += 2; continue }
                    if b == 34 { let end = i; i += 1; return (start, end, escaped) }
                    i += 1
                }
                return nil
            }
            func skipValue() -> (start: Int, end: Int)? {
                skipWS()
                guard i < n else { return nil }
                let start = i
                let b = ptr[i]
                if b == 34 {
                    guard scanString() != nil else { return nil }
                    return (start, i)
                }
                if b == 123 || b == 91 {
                    var depth = 0
                    while i < n {
                        let c = ptr[i]
                        if c == 34 { guard scanString() != nil else { return nil }; continue }
                        if c == 123 || c == 91 { depth += 1 }
                        else if c == 125 || c == 93 { depth -= 1; i += 1; if depth == 0 { return (start, i) }; continue }
                        i += 1
                    }
                    return nil
                }
                while i < n && ptr[i] != 44 && ptr[i] != 125 && ptr[i] != 32 && ptr[i] != 9 && ptr[i] != 10 && ptr[i] != 13 { i += 1 }
                return (start, i)
            }
            func eq(_ s: Int, _ e: Int, _ lit: StaticString) -> Bool {
                let len = lit.utf8CodeUnitCount
                guard e - s == len else { return false }
                return memcmp(ptr + s, lit.utf8Start, len) == 0
            }
            skipWS()
            guard i < n && ptr[i] == 123 else { return .fallback }
            i += 1
            var fields: [(kStart: Int, kEnd: Int, vStart: Int, vEnd: Int, isTitle: Bool)] = []
            fields.reserveCapacity(12)
            var titleRange: (Int, Int)?
            while i < n {
                skipWS()
                if i < n && ptr[i] == 125 { i += 1; break }
                guard let k = scanString(), !k.escaped else { return .fallback }
                skipWS()
                guard i < n && ptr[i] == 58 else { return .fallback }
                i += 1
                skipWS()
                if eq(k.start, k.end, "title") {
                    guard i < n && ptr[i] == 34, let v = scanString() else { return .miss }
                    if v.escaped { return .fallback }
                    titleRange = (v.start, v.end)
                    fields.append((k.start, k.end, v.start, v.end, true))
                } else if eq(k.start, k.end, "subtitle") {
                    if i < n && ptr[i] == 34 {
                        guard let v = scanString() else { return .fallback }
                        if v.escaped { return .fallback }
                        if v.end > v.start { return .miss }
                        fields.append((k.start, k.end, v.start - 1, v.end + 1, false))
                    } else {
                        guard let v = skipValue() else { return .fallback }
                        fields.append((k.start, k.end, v.start, v.end, false))
                    }
                } else if eq(k.start, k.end, "label") {
                    guard skipValue() != nil else { return .fallback }
                } else {
                    guard let v = skipValue() else { return .fallback }
                    fields.append((k.start, k.end, v.start, v.end, false))
                }
                skipWS()
                if i < n && ptr[i] == 44 { i += 1 }
            }
            guard let (ts, te) = titleRange, te > ts else { return .miss }
            var hasDigit = false
            for idx in ts..<te {
                let b = ptr[idx]
                if b >= 48 && b <= 57 { hasDigit = true }
                if b == 10 || b == 13 { return .miss }
            }
            guard hasDigit else { return .miss }
            let title = String(decoding: UnsafeBufferPointer(start: ptr + ts, count: te - ts), as: UTF8.self)
            guard !title.contains(where: \.isNewline) else { return .miss }
            let skeleton = collapseDigits(title)
            // Sort fields by key UTF-8 bytes so key order matches `JSONSerialization(.sortedKeys)`.
            fields.sort { a, b in
                let la = a.kEnd - a.kStart, lb = b.kEnd - b.kStart
                let cmp = memcmp(ptr + a.kStart, ptr + b.kStart, min(la, lb))
                return cmp != 0 ? cmp < 0 : la < lb
            }
            var out = Data()
            out.reserveCapacity(n)
            out.append(123) // '{'
            for (idx, f) in fields.enumerated() {
                if idx > 0 { out.append(44) } // ','
                out.append(34)
                out.append(ptr + f.kStart, count: f.kEnd - f.kStart)
                out.append(34)
                out.append(58)
                if f.isTitle {
                    out.append(34)
                    out.append(contentsOf: skeleton.utf8)
                    out.append(34)
                } else {
                    out.append(ptr + f.vStart, count: f.vEnd - f.vStart)
                }
            }
            out.append(125) // '}'
            return .hit(out, title)
        }
    }
    /// A single-line face whose title carries a count (e.g. `"3"`, `"♥ 42"`, `"12 replies"`),
    /// keyed by its digit-collapsed skeleton without its label, which measures nothing.
    static func numeral(_ data: Data) -> (face: Data, title: String)? {
        switch numeralFast(data) {
        case .hit(let face, let title): return (face, title)
        case .miss: return nil
        case .fallback: break
        }
        guard var o = try? JSONSerialization.jsonObject(with: data) as? [String: Any], let title = o["title"] as? String,
              !title.isEmpty, title.contains(where: \.isASCIIDigit), !title.contains(where: \.isNewline),
              (o["subtitle"] as? String)?.isEmpty ?? true else { return nil }
        o["title"] = collapseDigits(title)
        o["label"] = nil
        guard let face = try? JSONSerialization.data(withJSONObject: o, options: [.sortedKeys]) else { return nil }
        return (face, title)
    }
    /// The configured buttons a run of measurements shares, by face. A layout
    /// asks one face for its max-content, min-content and definite widths in
    /// turn; each is answered by the same configured button. The probes go at
    /// the end of the main turn that made them.
    private var probes: [Data: UIButton] = [:]
    private var probeContainer: UIView?
    private var probeTraits: FieldChromeCache.Traits?
    /// The probe container attached to `surface` for this main turn, for `layout agree` (LLP 1080.001 D3).
    var probeView: UIView? { precondition(Thread.isMainThread); return probeContainer }
    private func probe(_ face: ButtonFace, key: Data?, traits: UITraitCollection) -> (UIButton, configured: Bool) {
        let keyed = FieldChromeCache.Traits(traits)
        if probeTraits != keyed { dropProbes() }
        if let key, let button = probes[key] { return (button, true) }
        let container: UIView
        if let reused = probeContainer { container = reused } else {
            // A configured button reads Dynamic Type from its window during fitting.
            // Keep the probe in that hierarchy, hidden, without publishing any geometry.
            container = UIView()
            container.isHidden = true
            surface?.addSubview(container)
            container.traitOverrides.preferredContentSizeCategory = traits.preferredContentSizeCategory
            container.traitOverrides.legibilityWeight = traits.legibilityWeight
            container.traitOverrides.displayScale = max(1, traits.displayScale)
            probeContainer = container; probeTraits = keyed
            DispatchQueue.main.async { [weak self] in self?.dropProbes() }
        }
        let button = UIButton(configuration: ControlHost.configuration(face).0)
        container.addSubview(button)
        button.updateTraitsIfNeeded()
        if let key { probes[key] = button }
        return (button, false)
    }
    private func dropProbes() {
        probeContainer?.removeFromSuperview()
        probeContainer = nil; probeTraits = nil
        probes = [:]
    }
    /// `probe` names the face's bytes, whose configured button later
    /// measurements in this main turn reuse; without it the button is fresh.
    func measure(_ face: ButtonFace, widthKind: UInt8, width: CGFloat, traits: UITraitCollection, probe key: Data? = nil) -> ExactButtonMeasure {
        var title: NSAttributedString?
        return measure(face, widthKind: widthKind, width: width, traits: traits, probe: key, title: &title)
    }
    /// `title`: the configured title as its label lays it out.
    func measure(_ face: ButtonFace, widthKind: UInt8, width: CGFloat, traits: UITraitCollection, probe key: Data?, title: inout NSAttributedString?) -> ExactButtonMeasure {
        HostPhases.shared.count(.nativeControlMeasurements)
        precondition(Thread.isMainThread)
        var result = ExactButtonMeasure()
        var shown: NSAttributedString?
        traits.performAsCurrent {
            let (button, configured) = probe(face, key: key, traits: traits)
            defer { if key == nil { button.removeFromSuperview() } }
            if !configured { ButtonConfigurationIOS.apply(face, to: button, traits: traits, accent: nil) }
            // Auto Layout fitting returns a single-line height even for a wrapped
            // configured title. sizeThatFits matches required-width window layout.
            var minimumWidth: CGFloat?
            if widthKind == 1 {
                // sizeThatFits(0) returns the unwrapped title, not min-content.
                // Ask the same configured control for its widest unbreakable
                // title/subtitle, including the native insets, symbol and gap.
                var minimum = face
                minimum.title = TextEngine.widestButtonRun(face.title, whiteSpace: face.rows.title["white_space"]?.string) { run in
                    var candidate = face; candidate.title = run; candidate.subtitle = nil
                    ButtonConfigurationIOS.apply(candidate, to: button, traits: traits, accent: nil)
                    return button.sizeThatFits(CGSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)).width
                }
                minimum.subtitle = TextEngine.widestButtonRun(face.subtitle, whiteSpace: face.rows.subtitle["white_space"]?.string) { run in
                    var candidate = face; candidate.title = nil; candidate.subtitle = run
                    ButtonConfigurationIOS.apply(candidate, to: button, traits: traits, accent: nil)
                    return button.sizeThatFits(CGSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)).width
                }
                ButtonConfigurationIOS.apply(minimum, to: button, traits: traits, accent: nil)
                minimumWidth = button.sizeThatFits(CGSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)).width
                ButtonConfigurationIOS.apply(face, to: button, traits: traits, accent: nil)
            }
            let offeredWidth = widthKind == 0 ? max(0, width) : minimumWidth ?? CGFloat.greatestFiniteMagnitude
            button.layoutIfNeeded()
            let size = button.sizeThatFits(CGSize(width: offeredWidth, height: .greatestFiniteMagnitude))
            shown = button.titleLabel?.attributedText
            let scale = max(1, traits.displayScale)
            // A content width carries one device pixel more than the title
            // needs. The box is drawn between its edges rounded to the pixel
            // grid (PixelGrid), which can come out a pixel narrower than
            // layout's width, and UIKit wraps a title that does not fit its
            // drawn bounds: Recipe Finder's centred "Find a recipe" broke
            // onto a second line spilling out of its capsule (round 27).
            let slack = widthKind == 0 ? 0 : 1 / scale
            result = ExactButtonMeasure(width: Float((ceil(max(0, minimumWidth ?? size.width) * scale) / scale) + slack),
                height: Float(ceil(max(0, size.height) * scale) / scale), provisional: 0)
        }
        title = shown
        return result
    }
}

private extension Character {
    var isASCIIDigit: Bool { isASCII && isWholeNumber }
}

extension TextEngine {
    static let buttonMeasure: ExactButtonMeasureFn = { ctx, pointer in
        guard let ctx, let request = pointer?.pointee, let bytes = request.face else { return ExactButtonMeasure() }
        let engine = Unmanaged<TextEngine>.fromOpaque(ctx).takeUnretainedValue()
        let data = Data(bytes: bytes, count: request.face_len)
        return engine.buttonMeasurements?.answer(face: data, widthKind: request.width_kind, width: request.width) ?? ExactButtonMeasure()
    }
}
#endif
