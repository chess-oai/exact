#if EXACT_AGENT
import CoreFoundation
import Foundation

extension Agent {
    package static let nonFiniteKey = "nonFinite"
    package static let nonFinitePathLimit = 64
    package static let nonFiniteReason = "non-finite number"

    private enum ScanResult { case clean, nonFinite, invalid }
    private enum ScalarKind { case valid, nonFinite, invalid }
    private enum ScanItem { case visit(Any), leave(ObjectIdentifier) }

    private struct Frame {
        let keys: [NSString]?
        let dictSource: NSDictionary?
        let arraySource: NSArray?
        var index = 0
        let dictOut: NSMutableDictionary?
        let arrayOut: NSMutableArray?
    }

    /// Encode an agent reply to JSON. Clean replies pass untouched to `JSONSerialization`
    /// (byte-identical to direct encoding); non-finite numbers (`NaN`, `±infinity`) become
    /// `null`, with `"reason"`, up to `nonFinitePathLimit` paths, a remainder count, and
    /// per-top-level-field counts recorded under top-level `"nonFinite"` — or the first
    /// unused `"nonFinite_<n>"` key when the reply already holds a top-level `"nonFinite"`
    /// field (leaving caller fields and existing `"unavailable"` flags untouched). Valid
    /// finite JSON values are never altered; Core Animation's `CGRect.infinite` sentinel
    /// check stays restricted to geometry (`InspectionValue`).
    package static func encodeReply(_ object: [String: Any]) -> Data? {
        assert(nonFinitePathLimit > 0)
        let root = object as NSDictionary
        switch scan(root) {
        case .invalid:
            return nil
        case .clean:
            return try? JSONSerialization.data(withJSONObject: object)
        case .nonFinite:
            let (sanitized, paths, more, counts) = sanitize(root)
            assert(paths.count <= nonFinitePathLimit && more >= 0 && !counts.isEmpty && counts.values.reduce(0, +) == paths.count + more)
            assert(scan(sanitized) == .clean)
            let key = unusedDiagnosticKey(in: sanitized)
            assert(sanitized.object(forKey: key) == nil)
            sanitized.setObject([
                "reason": Self.nonFiniteReason,
                "paths": paths,
                "more": more,
                "counts": counts,
            ] as [String: Any], forKey: key)
            return try? JSONSerialization.data(withJSONObject: sanitized)
        }
    }

    private static func unusedDiagnosticKey(in object: NSDictionary) -> NSString {
        let base = Self.nonFiniteKey as NSString
        if object.object(forKey: base) == nil { return base }
        var suffix = 2
        while true {
            let candidate = "\(Self.nonFiniteKey)_\(suffix)" as NSString
            if object.object(forKey: candidate) == nil { return candidate }
            suffix += 1
        }
    }

    private static func classifyScalar(_ value: Any) -> ScalarKind {
        if value is NSString || value is NSNull { return .valid }
        if let n = value as? NSNumber {
            return CFGetTypeID(n) != CFBooleanGetTypeID() && !n.doubleValue.isFinite ? .nonFinite : .valid
        }
        return .invalid
    }

    /// Iteratively validate JSON scalar/container types and check for non-finite numbers without
    /// Swift `String` canonical key merging or Foundation's 512-container reader limit.
    private static func scan(_ root: NSDictionary) -> ScanResult {
        var stack: [ScanItem] = [.visit(root)]
        var ancestors: Set<ObjectIdentifier> = []
        var found = false
        while let item = stack.popLast() {
            switch item {
            case .leave(let id):
                ancestors.remove(id)
            case .visit(let value):
                if let dict = value as? NSDictionary {
                    if Swift.type(of: value) is NSDictionary.Type {
                        let id = ObjectIdentifier(dict)
                        guard ancestors.insert(id).inserted else { return .invalid }
                        stack.append(.leave(id))
                    }
                    for (rawKey, v) in dict {
                        guard rawKey is NSString else { return .invalid }
                        stack.append(.visit(v))
                    }
                } else if let array = value as? NSArray {
                    if Swift.type(of: value) is NSArray.Type {
                        let id = ObjectIdentifier(array)
                        guard ancestors.insert(id).inserted else { return .invalid }
                        stack.append(.leave(id))
                    }
                    for v in array { stack.append(.visit(v)) }
                } else {
                    switch classifyScalar(value) {
                    case .valid: break
                    case .nonFinite: found = true
                    case .invalid: return .invalid
                    }
                }
            }
        }
        assert(ancestors.isEmpty)
        return found ? .nonFinite : .clean
    }

    private static func sortedKeys(of dict: NSDictionary) -> [NSString] {
        // UTF-16 code-unit order keeps canonically equivalent keys (`\u00e9` vs `e\u0301`) distinct.
        (dict.allKeys as! [NSString]).sorted { $0.compare($1 as String, options: .literal) == .orderedAscending }
    }

    private static func sanitize(_ root: NSDictionary) -> (object: NSMutableDictionary, paths: [[Any]], more: Int, counts: [String: Int]) {
        var stack: [Frame] = [Frame(
            keys: sortedKeys(of: root), dictSource: root, arraySource: nil,
            dictOut: NSMutableDictionary(capacity: root.count), arrayOut: nil
        )]
        var prefix: [Any] = [], paths: [[Any]] = [], counts: [String: Int] = [:], more = 0
        func store(_ value: Any, at segment: Any, in index: Int) {
            if let key = segment as? NSString { stack[index].dictOut!.setObject(value, forKey: key) }
            else { stack[index].arrayOut!.add(value) }
        }
        while !stack.isEmpty {
            let top = stack.count - 1
            let child: Any, segment: Any
            if let keys = stack[top].keys {
                let i = stack[top].index
                if i == keys.count {
                    let done = stack.removeLast().dictOut!
                    if stack.isEmpty { assert(prefix.isEmpty); return (done, paths, more, counts) }
                    store(done, at: prefix.removeLast(), in: stack.count - 1)
                    continue
                }
                let key = keys[i]
                stack[top].index = i + 1
                child = stack[top].dictSource!.object(forKey: key)!
                segment = key
            } else {
                let i = stack[top].index, source = stack[top].arraySource!
                if i == source.count {
                    let done = stack.removeLast().arrayOut!
                    precondition(!stack.isEmpty)
                    store(done, at: prefix.removeLast(), in: stack.count - 1)
                    continue
                }
                stack[top].index = i + 1
                child = source.object(at: i)
                segment = i
            }
            if let dict = child as? NSDictionary {
                prefix.append(segment)
                stack.append(Frame(
                    keys: sortedKeys(of: dict), dictSource: dict, arraySource: nil,
                    dictOut: NSMutableDictionary(capacity: dict.count), arrayOut: nil
                ))
            } else if let array = child as? NSArray {
                prefix.append(segment)
                stack.append(Frame(
                    keys: nil, dictSource: nil, arraySource: array,
                    dictOut: nil, arrayOut: NSMutableArray(capacity: array.count)
                ))
            } else if classifyScalar(child) == .nonFinite {
                let topKey = String((prefix.first ?? segment) as! NSString)
                counts[topKey, default: 0] += 1
                if paths.count < nonFinitePathLimit { paths.append(prefix + [segment]) } else { more += 1 }
                store(NSNull(), at: segment, in: top)
            } else {
                store(child, at: segment, in: top)
            }
        }
        preconditionFailure("sanitize stack emptied without returning root")
    }
}
#endif
