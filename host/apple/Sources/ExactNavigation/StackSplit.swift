// @ref LLP 1115.002 D4, LLP 1127 D1 — which stacks show a list beside its
// detail, by the runner's rule (`Runner::stack_split`), read by every host
// that splits: the Mac (SplitMac.swift) and iOS (SplitIOS.swift).
import Foundation
import ExactKit
import CExact

/// A stack that shows its root route as a list beside its detail, as the
/// runner finds it (`exact_stack_split`; `Runner::stack_split`), over the
/// kernel's own tree.
struct StackSplit: Equatable {
    /// Mounted middle-column split data for a three-column stack (LLP 1127 D1).
    struct MiddleSplit: Equatable {
        let route: UInt32
        let placeholder: UInt32?
        let list: UInt32?
        let current: UInt32?
        let width: Double?
        let rows: [UInt32: UInt32]
        let locations: [UInt32: String]
    }

    /// Whether the root route asks for the split (`navigationSplit` is
    /// "split" or a width there, or its own child box is the placeholder);
    /// each host admits a split from it by its own rule (LLP 1127 D1, D22).
    let asked: Bool
    /// The root route's own placeholder box, which the split shows while
    /// nothing is selected: the runner's choice, which asked (LLP 1127 D1).
    let placeholder: UInt32?
    /// The list whose row pushes; nil where only the root route's ask (its
    /// `navigationSplit` or its placeholder box) splits the stack.
    let list: UInt32?
    /// Whether the list is written as a grid of columns, which an iPad
    /// outside a tab leaves pushed unless the root route asks (LLP 1127 D19).
    let grid: Bool
    /// The first visible row the app marks current.
    let current: UInt32?
    /// The list column's width as `navigationSplit` names it.
    let width: Double?
    /// Each route above the root that is a row's detail, by the route's id,
    /// with that row's press.
    let rows: [UInt32: UInt32]
    /// Each route above the root, by its id, with its location.
    let locations: [UInt32: String]
    /// Whether this root qualifies for a three-column split (`Runner::stack_split_triple`, LLP 1127 D1).
    let triple: Bool
    /// Whether this route itself is a qualifying middle column (`Runner::stack_split_middle`, LLP 1127 D1).
    let middle: Bool
    /// When `triple` is true and the second route in the stack is a qualifying middle column, its split data.
    let middleSplit: MiddleSplit?

    init(asked: Bool = false, placeholder: UInt32? = nil, list: UInt32?, grid: Bool = false, width: Double?, rows: [UInt32: UInt32], locations: [UInt32: String] = [:], current: UInt32? = nil, triple: Bool = false, middle: Bool = false, middleSplit: MiddleSplit? = nil) {
        (self.asked, self.placeholder, self.grid, self.current) = (asked, placeholder, grid, current)
        (self.list, self.width, self.rows, self.locations) = (list, width, rows, locations)
        (self.triple, self.middle, self.middleSplit) = (triple, middle, middleSplit)
    }

    private static func decodePairs(_ o: [String: Any]) -> (rows: [UInt32: UInt32], locations: [UInt32: String]) {
        let pairs = (o["rows"] as? [[Int]] ?? []).filter { $0.count == 2 }.map { (UInt32($0[0]), UInt32($0[1])) }
        let located = (o["locations"] as? [[Any]] ?? []).compactMap { pair -> (UInt32, String)? in
            guard pair.count == 2, let route = pair[0] as? Int, let url = pair[1] as? String else { return nil }
            return (UInt32(route), url)
        }
        return (Dictionary(pairs, uniquingKeysWith: { first, _ in first }),
                Dictionary(located, uniquingKeysWith: { first, _ in first }))
    }

    init?(json: Data) {
        guard let o = try? JSONSerialization.jsonObject(with: json) as? [String: Any] else { return nil }
        let decoded = Self.decodePairs(o)
        let mid: MiddleSplit? = (o["middleSplit"] as? [String: Any]).flatMap { m in
            guard let route = m["route"] as? Int else { return nil }
            let mp = Self.decodePairs(m)
            return MiddleSplit(route: UInt32(route), placeholder: (m["placeholder"] as? Int).map { UInt32($0) },
                               list: (m["list"] as? Int).map { UInt32($0) }, current: (m["current"] as? Int).map { UInt32($0) },
                               width: (m["width"] as? NSNumber)?.doubleValue, rows: mp.rows, locations: mp.locations)
        }
        self.init(asked: o["asked"] as? Bool ?? false, placeholder: (o["placeholder"] as? Int).map { UInt32($0) }, list: (o["list"] as? Int).map { UInt32($0) },
                  grid: o["grid"] as? Bool ?? false, width: (o["width"] as? NSNumber)?.doubleValue,
                  rows: decoded.rows, locations: decoded.locations, current: (o["current"] as? Int).map { UInt32($0) },
                  triple: o["triple"] as? Bool ?? false, middle: o["middle"] as? Bool ?? false, middleSplit: mid)
    }
}

/// A split rule the owner read (`SplitRead`), decoded.
struct HeardSplit {
    let read: SplitRead
    let rule: StackSplit?
    init(_ read: SplitRead, rule: StackSplit?? = nil) {
        self.read = read
        self.rule = rule ?? StackSplit(json: read.json)
    }
}

extension Runtime {
    /// Whether the stack whose root route is `view` splits, by the runner's
    /// rule; nil for one that pushes, and while the runner is busy.
    /// `retaining` keeps a list that split the stack while it has no row to
    /// act on (a search that matches nothing).
    func stackSplit(_ view: UInt32, retaining list: UInt32?) -> StackSplit? {
        stackSplitAnswer(view, retaining: list) ?? nil
    }

    /// `stackSplit`'s answer, or nil while the runner is busy: from a callback
    /// it waits on, no runtime call runs (`Owner.sync`), and a nil there says
    /// nothing about the stack.
    func stackSplitAnswer(_ view: UInt32, retaining list: UInt32?, excluding results: UInt32? = nil) -> StackSplit?? {
        on(busy: nil) {
            let len = exact_stack_split(rt, view, list ?? 0, results ?? 0)
            return .some(StackSplit(json: Data(bytes: exact_out(rt), count: Int(len))))
        }
    }
}
