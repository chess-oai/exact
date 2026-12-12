// The agent's photo library (LLP 1133.019 §10): what @exact/photos reads and
// adds to under the agent, where it asks PhotoKit for nothing. Its photos
// are this checkout's `fixture/agent-1.jpg` to `agent-6.jpg` (a drive runs
// on this Mac or its simulators), with fixed creation dates, agent-1 the
// newest; agent-3 is stored turned (EXIF orientation 6), agent-5 is in
// Display P3, and agent-2 is marked a screenshot (LLP 1133.019.000 D4). An
// add joins it, its file kept under the session's `app:/tmp/photos-library/`.
// What the app may see of it is the access the runner's status gives
// (`full`, `limited`, `none`) and, under `limited`, the selection (the
// agent's `selection`, else `agent-1` to `agent-3`) with the app's own adds,
// less the fixtures the agent's `deleted` names. Its journal is what
// `photoChanges` walks (LLP 1133.019.000 D5).
import CryptoKit
import Foundation
import ImageIO
import UniformTypeIdentifiers

final class AgentLibrary {
    struct Asset {
        let id: String
        let file: URL
        /// Its size as Photos shows it, orientation applied.
        let width: Int, height: Int
        /// Ms since the epoch.
        let created: Double
        /// Added by the app in this session.
        let own: Bool
        let type: String
        /// Content version for immutable fixtures; `nil` for app-writable imports
        /// backed by shared `app:/tmp`.
        let version: String?
        let location: PhotoLocation?
        var screenshot = false
    }

    /// The fixtures, beside this file's directory in the checkout.
    private static let fixtures = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("fixture")
    static let defaultSelection = ["agent-1", "agent-2", "agent-3"]

    private(set) var assets: [Asset] = []
    private var nextNumber = 1
    var access = "none"
    /// A new selection names a new store, so a token from before it expires.
    var selection = AgentLibrary.defaultSelection {
        didSet { if Set(selection) != Set(oldValue) { epoch = UUID().uuidString } }
    }
    /// The photos deleted, each journalled as it goes and as it comes back;
    /// an id the library never had is no photo to delete.
    var deleted: Set<String> = [] {
        didSet {
            deleted.formIntersection(assets.map(\.id))
            journal += deleted.subtracting(oldValue).sorted().map { ($0, false) }
            journal += oldValue.subtracting(deleted).sorted().map { ($0, true) }
        }
    }
    /// Each change in order, and whether it inserted the photo; a token's
    /// position counts them.
    private(set) var journal: [(id: String, insert: Bool)] = []
    /// This store's name: each launch makes a new library, so a token from
    /// another launch expires.
    private(set) var epoch = UUID().uuidString

    init(fixtures: URL = AgentLibrary.fixtures) {
        // 2026-0(7-n)-1n 10:(7n):00 UTC, as the fixtures' EXIF dates say.
        for n in 1...6 {
            let file = fixtures.appendingPathComponent("agent-\(n).jpg")
            var parts = DateComponents()
            parts.year = 2026; parts.month = 7 - n; parts.day = 10 + n; parts.hour = 10; parts.minute = 7 * n
            parts.timeZone = TimeZone(identifier: "UTC")
            let created = (Calendar(identifier: .gregorian).date(from: parts)?.timeIntervalSince1970 ?? 0) * 1000
            if let meta = Self.metadata(file), let data = try? Data(contentsOf: file) {
                assets.append(Asset(id: "agent-\(n)", file: file, width: meta.width, height: meta.height, created: created, own: false,
                                    type: meta.type, version: String(Self.sha256(data).prefix(16)), location: meta.location, screenshot: n == 2))
                nextNumber = max(nextNumber, n + 1)
            }
        }
    }

    /// The ids the app may read now.
    var visible: Set<String> {
        switch access {
        case "full": return Set(assets.map(\.id)).subtracting(deleted)
        case "limited": return Set(selection).union(assets.filter(\.own).map(\.id)).subtracting(deleted)
        default: return []
        }
    }

    func asset(_ id: String) -> Asset? { visible.contains(id) ? assets.first { $0.id == id } : nil }

    /// Of what the app may read, the screenshots alone when `screenshots`,
    /// newest first with the id ordering one date, at most `limit` that sort
    /// after `after`, and whether more do.
    func page(_ limit: Int, after: PageCursor.Key?, screenshots: Bool = false) -> (assets: [Asset], more: Bool) {
        let seen = visible
        var rest = assets.filter { seen.contains($0.id) && (!screenshots || $0.screenshot) }.sorted { ($0.created, $0.id) > ($1.created, $1.id) }
        if let after { rest = rest.filter { ($0.created, $0.id) < (after.date ?? -.infinity, after.id) } }
        return (Array(rest.prefix(limit)), rest.count > limit)
    }

    /// An add: the file, kept in `directory`, joins the library at the
    /// session's `now`. Nil for bytes that are no image.
    func add(_ data: Data, directory: URL, now: Double) -> Asset? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil), let uti = CGImageSourceGetType(source),
              let type = UTType(uti as String), type.conforms(to: .image), CGImageSourceGetCount(source) > 0 else { return nil }
        let highest = assets.compactMap { $0.id.hasPrefix("agent-") ? Int($0.id.dropFirst("agent-".count)) : nil }.max() ?? 0
        nextNumber = max(nextNumber, highest + 1)
        let id = "agent-\(nextNumber)"
        let file = directory.appendingPathComponent("\(id).\(type.preferredFilenameExtension ?? "img")")
        do {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            try data.write(to: file)
        } catch { return nil }
        guard let meta = Self.metadata(file) else { return nil }
        // The session's clock counts from 0 under the agent, so an add is dated
        // a day after the newest fixture, plus that clock: newer than all of them,
        // as a photo saved today is.
        let newest = assets.filter { !$0.own }.map(\.created).max() ?? 0
        // Imported photos live in app-writable `app:/tmp/photos-library/` shared across sessions,
        // so the substitute cannot guarantee the backing bytes stay unchanged.
        let asset = Asset(id: id, file: file, width: meta.width, height: meta.height, created: newest + 86_400_000 + now, own: true,
                          type: meta.type, version: nil, location: meta.location)
        nextNumber += 1
        assets.append(asset)
        journal.append((id, true))
        return asset
    }

    /// One page of the journal's changes from `from` up to `end` (LLP
    /// 1133.019.000 D2's fold): each photo changed once, by id after `after`,
    /// at most `limit`. A photo the app may read in the view is an upsert,
    /// `inserted` when its first change inserted it; any other is a removal.
    /// Nil when `after` is no photo the window changed, or its last, which no
    /// page of it ended on.
    func changes(from: Int, end: Int, after: String?, limit: Int, screenshots: Bool)
        -> (upserts: [(asset: Asset, inserted: Bool)], removed: [String], last: String?, more: Bool)? {
        var first: [String: Bool] = [:]
        for change in journal[from..<end] where first[change.id] == nil { first[change.id] = change.insert }
        if let after, first[after] == nil || !first.keys.contains(where: { $0 > after }) { return nil }
        let ids = first.keys.filter { id in after.map { id > $0 } ?? true }.sorted()
        let page = ids.prefix(limit), seen = visible
        var upserts: [(asset: Asset, inserted: Bool)] = [], removed: [String] = []
        for id in page {
            if seen.contains(id), let a = assets.first(where: { $0.id == id }), !screenshots || a.screenshot {
                upserts.append((a, first[id]!))
            } else {
                removed.append(id)
            }
        }
        return (upserts, removed, page.last, ids.count > page.count)
    }

    /// `asset` drawn upright for a box of `width` by `height` device pixels
    /// at `fit`: no larger than it is.
    func picture(_ asset: Asset, width: Int, height: Int, fit: String) -> CGImage? {
        guard let source = CGImageSourceCreateWithURL(asset.file as CFURL, nil) else { return nil }
        let w = Double(asset.width), h = Double(asset.height)
        let x = Double(width) / w, y = Double(height) / h
        let factor = fit == "contain" || fit == "scale-down" ? min(x, y) : max(x, y)
        let longest = min(max(w, h), (max(w, h) * factor).rounded(.up))
        let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
                                        kCGImageSourceCreateThumbnailWithTransform: true,
                                        kCGImageSourceThumbnailMaxPixelSize: max(1, Int(longest))]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }

    /// A file's upright size, media type, and optional EXIF GPS location.
    static func metadata(_ file: URL) -> (width: Int, height: Int, type: String, location: PhotoLocation?)? {
        guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
              let p = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              var w = p[kCGImagePropertyPixelWidth] as? Int, var h = p[kCGImagePropertyPixelHeight] as? Int else { return nil }
        if let o = p[kCGImagePropertyOrientation] as? Int, o >= 5 { swap(&w, &h) }
        let type = (CGImageSourceGetType(source)).flatMap { UTType($0 as String)?.preferredMIMEType } ?? "image/jpeg"
        return (w, h, type, location(from: p))
    }

    /// A file's upright size and media type.
    static func size(_ file: URL) -> (Int, Int, String)? {
        metadata(file).map { ($0.width, $0.height, $0.type) }
    }

    /// Parse EXIF GPS coordinates from an ImageIO properties dictionary.
    static func location(from properties: [CFString: Any]) -> PhotoLocation? {
        guard let gps = properties[kCGImagePropertyGPSDictionary] as? [CFString: Any],
              let rawLat = (gps[kCGImagePropertyGPSLatitude] as? NSNumber)?.doubleValue,
              let rawLon = (gps[kCGImagePropertyGPSLongitude] as? NSNumber)?.doubleValue,
              rawLat.isFinite, rawLon.isFinite, rawLat >= 0, rawLon >= 0,
              let latRef = (gps[kCGImagePropertyGPSLatitudeRef] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines).uppercased(),
              latRef == "N" || latRef == "S",
              let lonRef = (gps[kCGImagePropertyGPSLongitudeRef] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines).uppercased(),
              lonRef == "E" || lonRef == "W" else { return nil }
        let signedLat = latRef == "S" ? -rawLat : rawLat
        let signedLon = lonRef == "W" ? -rawLon : rawLon
        guard (-90.0...90.0).contains(signedLat), (-180.0...180.0).contains(signedLon) else { return nil }
        let lat = signedLat == 0 ? 0.0 : signedLat
        let lon = signedLon == 0 ? 0.0 : signedLon
        let altitude: Double?
        if let rawAlt = (gps[kCGImagePropertyGPSAltitude] as? NSNumber)?.doubleValue, rawAlt.isFinite, rawAlt >= 0 {
            let ref: Int?
            if let n = gps[kCGImagePropertyGPSAltitudeRef] as? NSNumber {
                ref = n.intValue
            } else if let s = gps[kCGImagePropertyGPSAltitudeRef] as? String {
                ref = Int(s.trimmingCharacters(in: .whitespacesAndNewlines))
            } else if gps[kCGImagePropertyGPSAltitudeRef] == nil {
                ref = 0
            } else {
                ref = nil
            }
            switch ref {
            case 0: altitude = rawAlt == 0 ? 0.0 : rawAlt
            case 1: altitude = rawAlt == 0 ? 0.0 : -rawAlt
            default: altitude = nil
            }
        } else {
            altitude = nil
        }
        return PhotoLocation(latitude: lat, longitude: lon, altitude: altitude)
    }

    static func sha256(_ data: Data) -> String { SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined() }
}
