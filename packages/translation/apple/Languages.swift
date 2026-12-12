// Languages for @exact/translation on Apple (LLP 1133.027 D7, §9): the tag
// table every native implementation shares, detection's results by the
// specification's algorithm, and the agent's fixed list and detection rule.
import Foundation

enum Languages {
    /// The agent's languages, every pair of two distinct ones `available` (§9).
    static let agent = ["ar", "de", "en", "es", "fr", "hi", "it", "ja", "ko", "pt", "ru", "zh", "zh-Hant"]

    private static func isAsciiLetter(_ c: Character) -> Bool { c.isASCII && c.isLetter }
    private static func isAsciiDigit(_ c: Character) -> Bool { c.isASCII && c.isNumber }
    private static func isAsciiAlnum(_ c: Character) -> Bool { c.isASCII && (c.isLetter || c.isNumber) }

    /// `tag` canonicalised as BCP 47 is (`zh-tw` is `zh-TW`), or nil for no tag. `zh_tw` and
    /// dangling extensions such as `en-a` are not structurally valid BCP 47, so they are refused
    /// as the web refuses them (D7).
    static func canonical(_ tag: String) -> String? {
        let parts = tag.split(separator: "-", omittingEmptySubsequences: false).map(String.init)
        guard let first = parts.first,
              ((2...3).contains(first.count) || (5...8).contains(first.count)),
              first.allSatisfy(isAsciiLetter) else { return nil }
        var out = [first.lowercased()]
        var i = 1
        if i < parts.count, parts[i].count == 4, parts[i].allSatisfy(isAsciiLetter) {
            out.append(parts[i].prefix(1).uppercased() + parts[i].dropFirst().lowercased())
            i += 1
        }
        if i < parts.count,
           (parts[i].count == 2 && parts[i].allSatisfy(isAsciiLetter))
           || (parts[i].count == 3 && parts[i].allSatisfy(isAsciiDigit)) {
            out.append(parts[i].uppercased())
            i += 1
        }
        var seenVariants = Set<String>()
        while i < parts.count {
            let p = parts[i]
            let isVariant = ((5...8).contains(p.count) && p.allSatisfy(isAsciiAlnum))
                || (p.count == 4 && p.first.map(isAsciiDigit) == true && p.allSatisfy(isAsciiAlnum))
            guard isVariant else { break }
            let lower = p.lowercased()
            guard seenVariants.insert(lower).inserted else { return nil }
            out.append(lower)
            i += 1
        }
        var seenSingletons = Set<String>()
        while i < parts.count {
            let singleton = parts[i].lowercased()
            guard singleton.count == 1, singleton.allSatisfy(isAsciiAlnum) else { return nil }
            if singleton == "x" { break }
            guard seenSingletons.insert(singleton).inserted else { return nil }
            out.append(singleton)
            i += 1
            var count = 0
            while i < parts.count, (2...8).contains(parts[i].count), parts[i].allSatisfy(isAsciiAlnum) {
                out.append(parts[i].lowercased())
                i += 1
                count += 1
            }
            guard count > 0 else { return nil }
        }
        if i < parts.count {
            guard parts[i].lowercased() == "x" else { return nil }
            out.append("x")
            i += 1
            guard i < parts.count else { return nil }
            while i < parts.count {
                guard (1...8).contains(parts[i].count), parts[i].allSatisfy(isAsciiAlnum) else { return nil }
                out.append(parts[i].lowercased())
                i += 1
            }
        }
        return out.joined(separator: "-")
    }

    /// D7's table: the script a region implies made explicit (`zh-TW` is `zh-Hant`; bare `zh`, `zh-Hans`), then the region dropped.
    static func scripted(_ tag: String) -> String {
        let parts = tag.split(separator: "-").map(String.init)
        guard let language = parts.first else { return tag }
        var i = 1
        var script: String?
        if i < parts.count, parts[i].count == 4, parts[i].allSatisfy(isAsciiLetter) {
            script = parts[i]
            i += 1
        }
        if language == "zh", script == nil {
            let region = i < parts.count && parts[i].count == 2 && parts[i].allSatisfy(isAsciiLetter) ? parts[i] : nil
            script = ["TW", "HK", "MO"].contains(region ?? "") ? "Hant" : "Hans"
        }
        return [language, script].compactMap { $0 }.joined(separator: "-")
    }

    /// `tag` truncated as LLP 1060 truncates until `listed` has it, or nil.
    static func listed(_ tag: String, in listed: [String]) -> String? {
        var parts = scripted(tag).split(separator: "-").map(String.init)
        while !parts.isEmpty {
            let t = parts.joined(separator: "-")
            if listed.contains(t) { return t }
            parts.removeLast()
        }
        return nil
    }

    /// Detection's results by the specification's algorithm (D7): the
    /// platform's probabilities sorted by confidence, those below the unknown
    /// share dropped, stopping once they sum to 0.99, and `und` last with the
    /// unknown share.
    static func results(_ hypotheses: [String: Double]) -> [[String: Any]] {
        let known = hypotheses.filter { $0.key != "und" }
        let unknown = hypotheses["und"] ?? max(0, 1 - known.values.reduce(0, +))
        var out: [[String: Any]] = [], sum = 0.0
        for (language, confidence) in known.sorted(by: { $0.value > $1.value }) {
            if confidence == 0 || confidence < unknown || sum >= 0.99 { break }
            out.append(["detectedLanguage": language, "confidence": confidence])
            sum += confidence
        }
        out.append(["detectedLanguage": "und", "confidence": unknown])
        return out
    }

    /// The agent's detection (§9): any kana letter is Japanese, then any Hangul
    /// letter Korean, else the first letter's script; nil where there is no letter.
    static func ruled(_ input: String) -> String? {
        let scalars = input.unicodeScalars
        // Match Unicode Script=Hiragana / Script=Katakana (excluding Common prolonged sound marks U+30FC, U+FF70
        // and non-letter punctuation such as U+30FB `・` and U+30A0 `゠`).
        let kana = { (s: Unicode.Scalar) in
            s.properties.isAlphabetic && s.value != 0x30FC && s.value != 0xFF70 && (
                (0x3041...0x309F).contains(s.value) || (0x30A1...0x30FF).contains(s.value) ||
                (0x31F0...0x31FF).contains(s.value) || (0xFF66...0xFF9D).contains(s.value)
            )
        }
        let hangul = { (s: Unicode.Scalar) in
            s.properties.isAlphabetic && (
                (0xAC00...0xD7A3).contains(s.value) || (0x1100...0x11FF).contains(s.value) ||
                (0x3131...0x318E).contains(s.value)
            )
        }
        if scalars.contains(where: kana) { return "ja" }
        if scalars.contains(where: hangul) { return "ko" }
        guard let first = scalars.first(where: { $0.properties.isAlphabetic }) else { return nil }
        let v = first.value
        if (0x4E00...0x9FFF).contains(v) || (0x3400...0x4DBF).contains(v) || (0x20000...0x2EBEF).contains(v) { return "zh" }
        if (0x0400...0x052F).contains(v) { return "ru" }
        if (0x0600...0x06FF).contains(v) || (0x0750...0x077F).contains(v) { return "ar" }
        if (0x0900...0x097F).contains(v) { return "hi" }
        if v < 0x0250 || (0x1E00...0x1EFF).contains(v) { return "en" }
        return nil
    }
}
