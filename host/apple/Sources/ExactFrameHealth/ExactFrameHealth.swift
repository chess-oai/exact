// The frame-health family (LLP 1047.001 D10, the roster's `frame_health`;
// LLP 1079.000): the collectors, the card and its charts, the reports and the
// agent's `perf frames` reads. An app's composition links this module unless
// its app.json turns frame health off; the core reaches it only through
// `FrameHealthLink`.
import ExactKit
import QuartzCore
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

public enum ExactFrameHealth {
    /// Set `FrameHealthLink`'s slots, before any session is made.
    public static func install() {
        FrameHealthLink.make = { FrameHealth() }
        #if os(iOS)
        FrameHealthLink.showCard = { DevMenu.frameHealthOverlay()?.setVisible($0) }
        #endif
    }
}

extension FrameHealth: FrameHealthHosting {
    package var nativeSource: (any FrameHealthHosting)? { nativeHealth }

    package func present() {
        chart?.present()
        maintain()
    }
}
