#if os(iOS)
import UIKit

/// A window above the app's for the host's apparatus: the frame-health card, the agent's capsule. A touch reaches it
/// only on what it shows or presents; everywhere else it passes to the app's window below.
package final class ApparatusWindow: UIWindow {
    override package func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let hit = super.hitTest(point, with: event)
        return hit === self || hit === rootViewController?.view ? nil : hit
    }

    override package var canBecomeKey: Bool { false }
}

/// An apparatus window's root: the status bar, its style and the orientations stay the app's topmost controller's.
package final class ApparatusWindowController: UIViewController {
    private var app: UIViewController? {
        var top = DevMenu.presenter
        while let child = top?.childForStatusBarStyle { top = child }
        return top
    }

    override package func loadView() {
        view = UIView()
        view.backgroundColor = .clear
    }

    override package var prefersStatusBarHidden: Bool { app?.prefersStatusBarHidden ?? false }
    override package var preferredStatusBarStyle: UIStatusBarStyle { app?.preferredStatusBarStyle ?? .default }
    override package var preferredStatusBarUpdateAnimation: UIStatusBarAnimation { app?.preferredStatusBarUpdateAnimation ?? .fade }
    override package var supportedInterfaceOrientations: UIInterfaceOrientationMask { DevMenu.presenter?.supportedInterfaceOrientations ?? .all }
    override package var prefersHomeIndicatorAutoHidden: Bool { DevMenu.presenter?.prefersHomeIndicatorAutoHidden ?? false }
}
#endif
