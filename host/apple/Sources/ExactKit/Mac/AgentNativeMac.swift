// @ref LLP 1080.001 — the AppKit walks behind `layout <target> native` and
// `layout agree`, as UIKit's (`AgentNativeIOS.swift`): ownership by
// identity, strays judged only in a subview list Exact owns. AppKit has no
// node pool and no flat leaves; its window is shared (two sessions of the
// sample host, sheets of unproven ownership), so the walk is the session's
// `ExactView` alone. `interactive` is absent: AppKit has no flag of its own,
// and `NodeView.inert` folds route and dialog policy (LLP 1080.001 §0 4).
#if os(macOS)
import AppKit

extension Agent {
    func layout(_ req: [String: Any]) -> [String: Any] {
        var reply = layout()
        guard let id = req["id"] as? Int else { return reply }
        let detail = layoutNodeDetail(id, includePlan: req["plan"] as? Bool == true)
        if let e = detail["error"] { return ["error": e] }
        reply["node"] = detail
        return reply
    }

    func layoutDetails(_ ids: [Int], plan: Bool, expected: SnapshotTags) -> [String: Any] {
        Self.assembleLayoutDetails(
            ids: ids,
            expected: expected,
            readTags: currentSnapshotTags,
            readDetail: { layoutNodeDetail($0, includePlan: plan) },
            clock: session.now(),
            viewport: presenter.viewport.contentView.bounds.size
        )
    }

    func nativeSubviews(_ id: UInt32, depth: Int, limit: Int, plan: Bool) -> [String: Any] {
        let runner = runnerNode(id, plan: plan)
        if let e = runner["error"] { return ["error": e] }
        // A stale id is refused before a layer is read.
        return showingHeldMotion { nativeSubviews(id, runner: runner, depth: depth, limit: limit, plan: plan) }
    }

    private func nativeSubviews(_ id: UInt32, runner: [String: Any], depth: Int, limit: Int, plan: Bool) -> [String: Any] {
        var reply: [String: Any]
        var root: NSView?, rootKind = "view"
        if presenter.textHost(id) != nil {
            reply = layout(["id": Int(id), "plan": plan])
            if reply["error"] != nil { return reply }
            reply["nodes"] = nil
            root = presenter.textHost(id)
            if presenter.views[id] == nil { rootKind = "inline-owner" }
        } else {
            let size = presenter.viewport.contentView.bounds.size
            reply = ["clock": session.now(), "viewport": ["w": Agent.r2(size.width), "h": Agent.r2(size.height)], "node": runner]
            var at = runner["parent"].flatMap { Agent.integer($0) }
            while let p = at, root == nil {
                if let v = presenter.views[UInt32(p)] { if v.kind == "svg" { root = v; rootKind = "svg-owner" }; break }
                at = runnerNode(UInt32(p))["parent"].flatMap { Agent.integer($0) }
            }
        }
        var node = reply["node"] as? [String: Any] ?? runner
        var native = node["native"] as? [String: Any] ?? [:]
        native["subviews"] = root.map { presenter.inspectionDump($0, kind: rootKind, depth: depth, limit: limit) { self.box($0) } }
            ?? ["unavailable": "no platform view for #\(id) (a live node no view or owner paints)"]
        node["native"] = native
        reply["node"] = node
        return reply
    }

    // MARK: D2 — `layout agree`

    func agreement(limit: Int) -> [String: Any] {
        let size = presenter.viewport.contentView.bounds.size
        var reply: [String: Any] = ["clock": session.now(), "viewport": ["w": Agent.r2(size.width), "h": Agent.r2(size.height)]]
        let scale = presenter.viewport.contentView.pixelScale ?? 1
        // A pixel, and the layout unit an edge is taken to before it is
        // rounded to one (`PixelGridMac.swift`).
        let report = AgreementReport(tolerance: 1 / max(scale, 1) + 1.0 / 64)
        guard let kernel = kernelFrames() else { return ["error": "layout agree: the runner's frames are unreadable"] }
        guard let exactView = presenter.session?.view else { return ["error": "layout agree: the session has no view"] }
        if exactView.window == nil { report.incomplete("no-window") }
        if let window = exactView.window {
            report.excluded = window.sheets.map { "sheet \(String(describing: Swift.type(of: $0)))" }
                + (window.childWindows ?? []).map { "child window \(String(describing: Swift.type(of: $0)))" }
        }
        presenter.inspectAgreement(roots: [(exactView, "ExactView")], kernel: kernel, inFlight: nativeInFlight() || settle() != nil, report: report) { self.box($0) }
        if currentEpoch() != kernel.epoch { report.incomplete("spanned") }
        reply["agreement"] = report.json(limit: limit)
        return reply
    }
}

extension Presenter {
    private static let platformKinds: Set<String> = ["video", "iframe", "native", "canvas", "canvas2d", "input", "textarea", "control"]

    private func liveView(_ v: NSView) -> NodeView? {
        guard let n = v as? NodeView, views[n.id] === n else { return nil }
        return n
    }

    private func inspectionJudges(_ v: NSView, owner: NodeView?) -> Bool {
        if let n = liveView(v) { return !Self.platformKinds.contains(n.kind) && n.props["hatch"] == nil }
        if v === root || v === session?.view { return true }
        if fixedOverlay.inspectionOwns(v, under: owner) { return true }
        if let o = owner {
            let containers: [NSView?] = [o.clipBox, o.scroll?.documentView, o.overlay, o.materialContent, o.glassGroupContent]
            if containers.contains(where: { $0 === v }) { return true }
        }
        return menus.inspectionOwns(v) || dialogs.inspectionOwns(v)
    }

    private func inspectionAccount(_ sub: NSView, in parent: NSView, owner: NodeView?) -> (role: String, owner: UInt32?)? {
        // A `position: fixed` holder (`FixedOverlayMac.swift`). Nothing of its owner's hangs
        // in it, so a hatched or platform owner excuses no view there.
        if fixedOverlay.inspectionOwns(sub, under: owner) { return ("fixed", owner?.id) }
        if let o = owner, !fixedOverlay.inspectionOwns(parent, under: o) {
            let id = o.id
            if sub === o.symbolClip || sub === o.symbolView || sub === o.symbolShape { return ("glyph", id) }
            if sub === o.materialView || sub === o.glassGroupView || sub === o.glassIsolation || sub === o.materialContent { return ("material", id) }
            if sub === o.clipBox { return ("clip", id) }
            if sub === o.metal || sub === o.overlay { return ("canvas", id) }
            if sub === o.field || sub === o.textArea || sub === o.textAreaScroll { return ("editor", id) }
            if o.inlineKeyViews.values.contains(where: { $0 === sub }) { return ("editor", id) }
            if sub === o.scroll { return ("scroll", id) }
            if sub === o.video || sub === o.web || sub is FrameScaleHolder { return ("heavy", id) }
            if sub === controls.controls[id] { return ("control", id) }
            if segments.inspectionOwns(sub) { return ("segment", id) }
            if Self.platformKinds.contains(o.kind) || o.props["hatch"] != nil { return ("platform", id) }
        }
        // A content region's surface (`RegionController.flush`): this
        // session's, by its controller; its interior is the region's own.
        if session?.regions.ownsSurface(sub) == true { return ("region", owner?.id) }
        if menus.inspectionOwns(sub) { return ("menu", owner?.id) }
        if dialogs.inspectionOwns(sub) { return ("dialog", owner?.id) }
        if navigation.inspectionOwns(sub) { return ("ground", owner?.id) }
        if titleBarRegions.inspectionOwns(sub) { return ("titlebar-region", nil) }
        if sub === viewport { return ("viewport", nil) }
        if sub === root { return ("document", nil) }
        if sub.nextResponder is NSViewController { return ("controller", nil) }
        return nil
    }

    private func inspectionHider(_ n: NodeView) -> String? {
        if n.placementHidden { return "placement" }
        // Lifted out of a hidden ancestor's view, so hidden itself (`fixedHidden`, LLP 1083.001 D4).
        if n.props["fixedHidden"] == "true" { return "fixed" }
        if segments.hides(n) { return "segments" }
        if menus.hides(n) { return "menus" }
        if navigation.hides(n) { return "navigation" }
        if toolbar.hides(n) { return "toolbar" }
        if sidebar.hides(n) { return "sidebar" }
        return nil
    }

    /// D1: the views under `root`, preorder, bounded; `box` puts a view in
    /// the viewport's space.
    func inspectionDump(_ root: NSView, kind: String, depth: Int, limit: Int, box: (NSView) -> CGRect) -> [String: Any] {
        var leaving = Set<ObjectIdentifier>()
        for l in self.leaving.values { leaving.insert(ObjectIdentifier(l.view)); for m in l.members { leaving.insert(ObjectIdentifier(m)) } }
        var entries: [[String: Any]] = [], truncated: [String] = []
        func cut(_ reason: String) { if !truncated.contains(reason) { truncated.append(reason) } }
        func visit(_ v: NSView, _ d: Int, parent: NSView?, owner: NodeView?) {
            guard entries.count < limit else { cut("limit"); return }
            var e: [String: Any] = ["kind": "view", "depth": d, "class": String(describing: Swift.type(of: v)), "frame": AgreementReport.rect(box(v)),
                                    "hidden": v.isHidden, "alpha": Agent.r2(v.alphaValue)]
            if let layer = v.layer {
                var l: [String: Any] = ["masksToBounds": layer.masksToBounds, "zPosition": Double(layer.zPosition)]
                let t = layer.transform
                if !CATransform3DIsIdentity(t) {
                    if CATransform3DIsAffine(t) {
                        let a = CATransform3DGetAffineTransform(t)
                        l["transform"] = [a.a, a.b, a.c, a.d, a.tx, a.ty].map { Agent.r2($0) }
                    } else { l["transform"] = "3d" }
                }
                e["layer"] = l
            }
            let n = liveView(v)
            if let n { e["node"] = Int(n.id) }
            else if let retired = v as? NodeView, retired.held { e["role"] = "retired"; entries.append(e); return } // LLP 1072 §3.5
            else if leaving.contains(ObjectIdentifier(v)) { e["role"] = "leaving" }
            else if let parent, let a = inspectionAccount(v, in: parent, owner: owner) { e["role"] = a.role; if let o = a.owner { e["owner"] = Int(o) } }
            else { e["role"] = "unaccounted" }
            let nextOwner = n ?? owner
            let entered = n != nil || inspectionJudges(v, owner: nextOwner)
            if !entered, !v.subviews.isEmpty { e["opaque"] = "platform"; e["children"] = v.subviews.count }
            entries.append(e)
            guard entered else { return }
            if d + 1 > depth { if !v.subviews.isEmpty { cut("depth") }; return }
            for sub in v.subviews { visit(sub, d + 1, parent: v, owner: nextOwner) }
        }
        visit(root, 0, parent: nil, owner: root as? NodeView)
        var out: [String: Any] = ["root": kind, "depth": depth, "limit": limit, "count": entries.count, "complete": truncated.isEmpty, "entries": entries]
        if !truncated.isEmpty { out["truncated"] = truncated }
        return out
    }

    /// D2: walk `roots`, then compare frames; `box` puts a view in the
    /// viewport's space for a disagreement's report.
    func inspectAgreement(roots: [(NSView, String)], kernel: KernelFrames, inFlight: Bool, report: AgreementReport,
                          box: (NSView) -> CGRect) {
        if !kernel.complete { report.incomplete("frames-cap") }
        if inFlight { report.incomplete("in-flight") }
        report.walked = roots.map(\.1)
        var leaving = Set<ObjectIdentifier>()
        for l in self.leaving.values { leaving.insert(ObjectIdentifier(l.view)); for m in l.members { leaving.insert(ObjectIdentifier(m)) } }
        var seen: [UInt32: NodeView] = [:]
        var stack: [(NSView, NodeView?)] = roots.reversed().map { ($0.0, nil) }
        walk: while let (v, owner) = stack.popLast() {
            let judged = inspectionJudges(v, owner: owner)
            for sub in v.subviews.reversed() {
                report.views += 1
                if report.views > AgreementReport.walkCap { report.incomplete("walk-cap"); break walk }
                if judged { report.judged += 1 } else {
                    report.opaque += 1
                    if let what = elements.regionOwner(of: sub) { report.opaqueBy[what, default: 0] += 1 }
                }
                if let n = sub as? NodeView {
                    // In the presenter's map is not alive: the kernel must
                    // still have the node (a complete `frames`), or the view
                    // is a retired one the map forgot to drop.
                    if views[n.id] === n, kernel.complete, kernel.frames[n.id] == nil {
                        var fields: [String: Any] = ["class": "NodeView", "retired": Int(n.id), "inMap": true, "frame": AgreementReport.rect(box(n))]
                        if let o = owner { fields["under"] = Int(o.id) }
                        report.add("stray", fields)
                        continue
                    }
                    if views[n.id] === n {
                        seen[n.id] = n
                        report.hiddenCompared += 1
                        let hider = inspectionHider(n)
                        let displayNone = kernel.frames[n.id]?.displayNone ?? (n.style["display"]?.string == "none")
                        if n.isHidden {
                            if let hider { report.claim(hider) }
                            else if displayNone { report.claim("display") }
                            else { report.add("hidden", ["id": Int(n.id), "native": ["hidden": true], "expected": ["hidden": false]]) }
                        } else if n.placementHidden {
                            report.add("hidden", ["id": Int(n.id), "native": ["hidden": false], "expected": ["hidden": true], "hider": "placement"])
                        } else if displayNone {
                            report.add("hidden", ["id": Int(n.id), "native": ["hidden": false], "expected": ["hidden": true], "hider": "display"])
                        }
                        stack.append((n, n))
                        continue
                    }
                    if leaving.contains(ObjectIdentifier(n)) { continue }
                    // An unmapped node view is a leak wherever it hangs (D3).
                    do {
                        var fields: [String: Any] = ["class": "NodeView", "retired": Int(n.id), "frame": AgreementReport.rect(box(n))]
                        if let o = owner { fields["under"] = Int(o.id) }
                        report.add("stray", fields)
                    }
                    continue
                }
                if judged, inspectionAccount(sub, in: v, owner: owner) == nil {
                    var fields: [String: Any] = ["class": String(describing: Swift.type(of: sub)), "frame": AgreementReport.rect(box(sub))]
                    if let o = owner { fields["under"] = Int(o.id) }
                    report.add("stray", fields)
                    continue
                }
                stack.append((sub, owner))
            }
        }
        for (id, l) in self.leaving {
            report.leaving += 1
            if !l.view.routeInert || !l.view.isAccessibilityHidden() {
                report.add("leaving-interactive", ["id": Int(id), "inert": l.view.routeInert, "accessibilityHidden": l.view.isAccessibilityHidden()])
            }
        }
        if !inFlight { compareFrames(kernel, seen: seen, report: report) }
        labelDisagreements(report, kernel: kernel)
    }

    /// testIds from the snapshot the walk read, never a later tree: a live
    /// node (mapped and in `frames`) gives its own; a retired one none.
    private func labelDisagreements(_ report: AgreementReport, kernel: KernelFrames) {
        func testId(_ id: Any?) -> String? {
            guard let id = id as? Int, let v = views[UInt32(id)], kernel.frames[UInt32(id)] != nil else { return nil }
            return v.props["testId"]
        }
        report.found = report.found.map { d in
            var d = d
            if let t = testId(d["id"]) { d["testId"] = t }
            if let t = testId(d["under"]) { d["underTestId"] = t }
            return d
        }
    }

    private func compareFrames(_ kernel: KernelFrames, seen: [UInt32: NodeView], report: AgreementReport) {
        for id in kernel.order {
            guard let f = kernel.frames[id] else { continue }
            if f.inlineRun { report.skip("inline"); continue }
            if f.hostOwned { report.skip("region"); continue }
            guard let v = views[id] else {
                if inlineOwners[id] != nil { report.skip("inline"); continue }
                var at = f.parent, svg = false
                while let p = at { if let pv = views[p] { svg = pv.kind == "svg"; break }; at = kernel.frames[p]?.parent }
                report.skip(svg ? "svg" : "unviewed")
                continue
            }
            guard seen[id] === v, v.window != nil else { report.skip("offWindow"); continue }
            if v.placedAncestor != nil { report.skip("placed"); continue }
            if menus.projects(v) || dialogs.projects(v) { report.skip("projected"); continue }
            if toolbar.hides(v) || sidebar.suppresses(v) { report.skip("projected"); continue }
            if f.transformed || v.frameRotation != 0 || v.layer.map({ !CATransform3DIsIdentity($0.transform) }) == true { report.skip("transformed"); continue }
            if v.layer?.animationKeys()?.isEmpty == false { report.skip("animating"); continue }
            let sv = v.superview
            var sizeOnly = false
            if let parent = f.parent {
                guard let pv = views[parent] else { report.skip("reparented"); continue }
                if sv === pv {
                } else if sv === pv.scroll?.documentView || sv === pv.overlay {
                    sizeOnly = true
                } else if let sv, [pv.clipBox, pv.materialContent, pv.glassGroupContent].contains(where: { $0 === sv }) {
                    sizeOnly = !(sv.frame == pv.bounds && sv.bounds.origin == .zero)
                } else { report.skip("reparented"); continue }
                if collections.owns(parent) { sizeOnly = true }
            } else if sv !== root { report.skip("reparented"); continue }
            // A box is compared where it is placed, less what reach draws past it (LLP 1123 D13)
            report.compare(id, kernel: f.rect, native: v.placedFrame, sizeOnly: sizeOnly)
        }
    }
}
#endif
