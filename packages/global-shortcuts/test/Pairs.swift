// Appended to GlobalShortcuts.swift by pairs.test.mjs to test delivery without an Accessibility grant.
private extension HotKeys {
    static func testPairs() -> [String] {
        var failures: [String] = []
        // Key codes and device flags from HIToolbox/Events.h and IOKit/hidsystem/IOLLEvent.h.
        let pairs: [(String, UInt16, UInt16, UInt, UInt, NSEvent.ModifierFlags)] = [
            ("Meta+Meta", 55, 54, 0x8, 0x10, .command),
            ("Shift+Shift", 56, 60, 0x2, 0x4, .shift),
            ("Control+Control", 59, 62, 0x1, 0x2000, .control),
            ("Alt+Alt", 58, 61, 0x20, 0x40, .option),
        ]
        for (keys, left, right, leftMask, rightMask, generic) in pairs {
            for (first, second, firstMask, secondMask) in [(left, right, leftMask, rightMask), (right, left, rightMask, leftMask)] {
                let firstOnly = NSEvent.ModifierFlags(rawValue: generic.rawValue | firstMask)
                let secondOnly = NSEvent.ModifierFlags(rawValue: generic.rawValue | secondMask)
                let both = firstOnly.union(secondOnly)
                func run(_ name: String, _ events: [(UInt16, NSEvent.ModifierFlags, Int)]) {
                    let registry = HotKeys()
                    var received: [String] = []
                    let context = ExactPackageContext(agent: false, session: "pairs", changed: { _ in }, log: { _ in }, now: { 0 },
                        emit: { name, args, registration in
                            let detail = args.last as? [String: String] ?? [:]
                            let number = registration.map { "\($0)" } ?? "none"
                            received.append("\(name) \(args.first as? String ?? "") \(detail["id"] ?? "") \(detail["keys"] ?? "") #\(number)")
                        })
                    let module = GlobalShortcutsModule(context: context)
                    let chord = Chord(number: 1)
                    registry.chords[keys] = chord
                    registry.add(chord, id: "palette", registration: 7, by: module)
                    var expected: [String] = []
                    var previousPresses = 0
                    var held = false
                    for (index, step) in events.enumerated() {
                        let (code, flags, presses) = step
                        let event = NSEvent.keyEvent(with: .flagsChanged, location: .zero, modifierFlags: flags,
                            timestamp: Double(index), windowNumber: 0, context: nil, characters: "",
                            charactersIgnoringModifiers: "", isARepeat: false, keyCode: code)!
                        registry.flags(event)
                        registry.flags(event)
                        let bothDown = flags.contains(both)
                        if !bothDown || code == left || code == right {
                            if held { expected.append("globalshortcutup palette palette \(keys) #7") }
                            held = bothDown
                        }
                        if presses > previousPresses { expected.append("globalshortcut palette palette \(keys) #7") }
                        previousPresses = presses
                        if received != expected {
                            failures.append("\(keys), first=\(first), \(name), event \(index): expected \(expected), got \(received)")
                        }
                    }
                }
                run("first observed event is a release", [
                    (first, [], 0), (second, secondOnly, 0), (second, [], 0),
                    (second, secondOnly, 0), (second, [], 0),
                    (first, firstOnly, 0), (second, both, 1), (first, secondOnly, 1),
                    (first, both, 2), (second, firstOnly, 2), (first, [], 2),
                ])
                run("missed release", [
                    (first, firstOnly, 0), (second, secondOnly, 0),
                    (first, both, 1), (first, secondOnly, 1), (second, [], 1),
                ])
                run("other side already held when monitoring starts", [
                    (second, both, 1), (second, firstOnly, 1), (second, both, 2),
                ])
                run("release missed while other side stays held", [
                    (first, firstOnly, 0), (second, both, 1),
                    (second, both, 2), (second, firstOnly, 2), (first, [], 2),
                ])
                run("unrelated flag reveals a missed release", [
                    (second, both, 1), (57, firstOnly.union(.capsLock), 1), (second, both, 2),
                ])
                run("unrelated modifier changes and releases", [
                    (first, firstOnly, 0), (second, both, 1),
                    (57, both.union(.capsLock), 1), (57, both, 1),
                    (first, secondOnly, 1), (first, [], 1), (second, secondOnly, 1),
                ])
            }
        }
        for (keys, left, right, leftMask, rightMask, _) in pairs where keys == "Meta+Meta" || keys == "Alt+Alt" {
            let side = keys == "Meta+Meta" ? "MetaRight" : "AltRight"
            let registry = HotKeys(), chord = Chord(number: 1)
            var events: [String] = []
            let reader = GlobalShortcutsModule(context: ExactPackageContext(agent: false, session: "side",
                changed: { _ in }, log: { _ in }, now: { 0 }, emit: { name, args, registration in
                    events.append("\(name) \(args[0]) #\(registration.map { "\($0)" } ?? "none")")
                }))
            registry.chords[side] = chord
            registry.add(chord, id: "fade", registration: 11, by: reader)
            func flags(_ code: UInt16, _ mask: UInt, _ time: Double) {
                let event = NSEvent.keyEvent(with: .flagsChanged, location: .zero, modifierFlags: .init(rawValue: mask),
                    timestamp: time, windowNumber: 0, context: nil, characters: "", charactersIgnoringModifiers: "",
                    isARepeat: false, keyCode: code)!
                registry.flags(event)
                registry.flags(event)
            }
            flags(left, leftMask, 0)
            flags(left, 0, 1)
            flags(right, rightMask, 2)
            flags(left, leftMask | rightMask, 3)
            flags(left, rightMask, 4)
            flags(right, 0, 5)
            if events != ["globalshortcut fade #11", "globalshortcutup fade #11"] {
                failures.append("\(side) edges: \(events)")
            }
            flags(right, rightMask, 6)
            // After a missed release, the next press starts a new hold.
            flags(right, rightMask, 7)
            registry.release(side, id: "fade", by: reader)
            flags(right, 0, 8)
            // The withdrawal's release names the press's registration too.
            if events != Array(repeating: ["globalshortcut fade #11", "globalshortcutup fade #11"], count: 3).flatMap({ $0 }) {
                failures.append("\(side) withdrawal: \(events)")
            }
        }
        let registry = HotKeys()
        var events: [String] = []
        func reader(_ session: String) -> GlobalShortcutsModule {
            GlobalShortcutsModule(context: ExactPackageContext(agent: false, session: session, changed: { _ in },
                log: { _ in }, now: { 0 }, emit: { name, args, registration in
                    events.append("\(session) \(name) \(args[0]) #\(registration.map { "\($0)" } ?? "none")")
                }))
        }
        let a = reader("a"), b = reader("b")
        let chord = Chord(number: 1), keys = "Meta+Meta"
        registry.chords[keys] = chord
        registry.add(chord, id: "fade", registration: 3, by: a)
        registry.add(chord, id: "show", registration: 4, by: b)
        registry.press(keys, chord)
        chord.readers.reverse()
        registry.lift(keys, chord)
        registry.press(keys, chord)
        registry.release(keys, id: "show", by: b)
        registry.add(chord, id: "show", registration: 5, by: b)
        registry.lift(keys, chord)
        let expected = ["a globalshortcut fade #3", "a globalshortcutup fade #3", "b globalshortcut show #4",
                        "b globalshortcutup show #4"]
        if events != expected {
            failures.append("edges follow their reader and its registration: \(events)")
        }
        return failures
    }
}

private extension GlobalShortcutsModule {
    static func testPointer() -> [String] {
        var failures: [String] = []
        func check(_ ok: Bool, _ why: String) {
            if !ok { failures.append("globalPointer: \(why)") }
        }
        // 1. Button mapping, modifiers, LLP 1178 D2 coordinate flip, and ms timestamp.
        let cases: [(NSEvent.EventType, Int, String, Int)] = [
            (.leftMouseDown, 0, "globalpointerdown", 0),
            (.leftMouseUp, 0, "globalpointerup", 0),
            (.rightMouseDown, 1, "globalpointerdown", 2),
            (.rightMouseUp, 1, "globalpointerup", 2),
            (.otherMouseDown, 2, "globalpointerdown", 1),
            (.otherMouseUp, 2, "globalpointerup", 1),
            (.otherMouseDown, 3, "globalpointerdown", 3),
            (.otherMouseUp, 4, "globalpointerup", 4),
        ]
        for (type, num, expectedName, expectedButton) in cases {
            let ev = NSEvent.mouseEvent(
                with: type,
                location: NSPoint(x: 320.5, y: 900.0),
                modifierFlags: [.command, .shift],
                timestamp: 12.5,
                windowNumber: 0,
                context: nil,
                eventNumber: 1,
                clickCount: 1,
                pressure: 1.0
            )!
            // `otherMouse*` needs `CGEvent` to carry buttonNumber > 2; verify left/right directly and middle/other via CGEvent.
            let target: NSEvent
            if type == .otherMouseDown || type == .otherMouseUp {
                let cgType: CGEventType = type == .otherMouseDown ? .otherMouseDown : .otherMouseUp
                let cg = CGEvent(mouseEventSource: nil, mouseType: cgType,
                                 mouseCursorPosition: CGPoint(x: -120.5, y: 40.0),
                                 mouseButton: CGMouseButton(rawValue: UInt32(num)) ?? .center)!
                cg.setIntegerValueField(.mouseEventButtonNumber, value: Int64(num))
                cg.flags = [.maskAlternate, .maskControl]
                cg.timestamp = 12_500_000_000
                target = NSEvent(cgEvent: cg) ?? ev
            } else {
                target = ev
            }
            guard let (name, detail) = GlobalShortcutsModule.pointerEdge(target) else {
                failures.append("globalPointer: nil for \(expectedName) button=\(expectedButton)")
                continue
            }
            check(name == expectedName, "name \(name) != \(expectedName)")
            check((detail["button"] as? Int) == expectedButton, "button \(String(describing: detail["button"])) != \(expectedButton)")
            if type == .otherMouseDown || type == .otherMouseUp {
                check((detail["screenX"] as? Double) == -120.5, "cg screenX \(String(describing: detail["screenX"]))")
                check((detail["screenY"] as? Double) == 40.0, "cg screenY \(String(describing: detail["screenY"]))")
                check((detail["altKey"] as? Bool) == true, "altKey")
                check((detail["ctrlKey"] as? Bool) == true, "ctrlKey")
                check((detail["metaKey"] as? Bool) == false, "metaKey")
                check((detail["shiftKey"] as? Bool) == false, "shiftKey")
            } else {
                let expectedY = Double(ExactScreenGeometry.primaryTop) - 900.0
                check((detail["screenX"] as? Double) == 320.5, "appkit screenX \(String(describing: detail["screenX"]))")
                check((detail["screenY"] as? Double) == expectedY, "appkit screenY \(String(describing: detail["screenY"])) != \(expectedY)")
                check((detail["metaKey"] as? Bool) == true, "metaKey")
                check((detail["shiftKey"] as? Bool) == true, "shiftKey")
                check((detail["altKey"] as? Bool) == false, "altKey")
                check((detail["ctrlKey"] as? Bool) == false, "ctrlKey")
                check((detail["timeStamp"] as? Double) == 12_500.0, "timeStamp \(String(describing: detail["timeStamp"]))")
            }
        }
        // AppKit fallback coordinate flip when cgEvent is nil (primary and negative secondary display).
        let flippedPrimary = GlobalShortcutsModule.pointerPoint(nil, locationInWindow: NSPoint(x: 320.5, y: 900.0), primaryTop: 1080.0)
        check(flippedPrimary == CGPoint(x: 320.5, y: 180.0), "flipped primary \(flippedPrimary)")
        let flippedSecondary = GlobalShortcutsModule.pointerPoint(nil, locationInWindow: NSPoint(x: -120.5, y: 1120.0), primaryTop: 1080.0)
        check(flippedSecondary == CGPoint(x: -120.5, y: -40.0), "flipped secondary \(flippedSecondary)")
        // Non-button events (moves and drags) must be ignored.
        for ignored in [NSEvent.EventType.mouseMoved, .leftMouseDragged, .rightMouseDragged] {
            let ev = NSEvent.mouseEvent(
                with: ignored, location: .zero, modifierFlags: [], timestamp: 1.0,
                windowNumber: 0, context: nil, eventNumber: 1, clickCount: 0, pressure: 0
            )!
            check(GlobalShortcutsModule.pointerEdge(ev, primaryTop: 1080.0) == nil, "ignored \(ignored)")
        }

        // 2. Registration lifecycle: emit carries registration number, refresh is idempotent,
        // stale read/release are rejected/ignored, matching release and destroy stop delivery.
        var emitted: [(String, UInt64?, Int)] = []
        let context = ExactPackageContext(
            agent: false, session: "pointer", changed: { _ in }, log: { _ in }, now: { 0 },
            emit: { name, args, registration in
                let detail = args.first as? [String: Any]
                emitted.append((name, registration, detail?["button"] as? Int ?? -1))
            }
        )
        let module = GlobalShortcutsModule(context: context)
        let click = NSEvent.mouseEvent(
            with: .leftMouseDown, location: NSPoint(x: 10, y: 20), modifierFlags: [],
            timestamp: 1.0, windowNumber: 0, context: nil, eventNumber: 1, clickCount: 1, pressure: 1
        )!
        // Before listening, deliverPointer emits nothing.
        module.deliverPointer(click)
        check(emitted.isEmpty, "emitted before listening")

        // Install a real monitor (or exercise the active slot if headless).
        var firstReply: [String: Any]?
        context.registration = 7
        module.later("globalPointer", [:], preferred: nil) { firstReply = $0 }
        context.registration = nil
        if firstReply?["listening"] as? Bool != true {
            // Headless environment with no WindowServer: seed the slot to verify lifecycle logic.
            module.pointerMonitor = NSObject()
            module.pointerRegistration = 7
        }
        module.deliverPointer(click)
        check(emitted.count == 1 && emitted[0].0 == "globalpointerdown" && emitted[0].1 == 7 && emitted[0].2 == 0,
              "emitted under reg 7: \(emitted)")

        // Same-registration refresh keeps the monitor and replies listening: true.
        var refreshReply: [String: Any]?
        context.registration = 7
        module.later("globalPointer", [:], preferred: nil) { refreshReply = $0 }
        context.registration = nil
        check(refreshReply?["listening"] as? Bool == true, "refresh reply: \(String(describing: refreshReply))")

        // Stale read (reg 6 < 7) fails AbortError without disturbing reg 7.
        var staleReply: [String: Any]?
        context.registration = 6
        module.later("globalPointer", [:], preferred: nil) { staleReply = $0 }
        context.registration = nil
        check(staleReply?["error"] as? String == "AbortError", "stale reply: \(String(describing: staleReply))")
        check(module.pointerRegistration == 7, "stale read overwrote reg")

        // Stale release (reg 6 != 7) does not stop reg 7.
        context.registration = 6
        module.release("globalPointer", args: [:])
        context.registration = nil
        check(module.pointerMonitor != nil && module.pointerRegistration == 7, "stale release stopped reg 7")

        // Matching release (reg 7) stops observation and clears state.
        context.registration = 7
        module.release("globalPointer", args: [:])
        context.registration = nil
        check(module.pointerMonitor == nil && module.pointerRegistration == nil, "matching release did not clear state")
        module.deliverPointer(click)
        check(emitted.count == 1, "emitted after release")

        // Destroy tears down an active registration cleanly.
        var destroyed = false
        context.registration = 9
        module.later("globalPointer", [:], preferred: nil) { _ in }
        context.registration = nil
        module.destroy { destroyed = true }
        check(destroyed && module.pointerMonitor == nil && module.pointerRegistration == nil, "destroy did not stop monitor")

        return failures
    }
}

@main
private struct PairTests {
    static func main() {
        let failures = HotKeys.testPairs() + GlobalShortcutsModule.testPointer()
        for failure in failures { print("FAIL: \(failure)") }
        print("global-shortcuts swift tests: \(failures.count) failures")
        exit(failures.isEmpty ? 0 : 1)
    }
}
