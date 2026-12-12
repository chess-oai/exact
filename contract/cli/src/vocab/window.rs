//! The session window's own commands: what `contract vocab` says of each.

/// A window command's text after "host command".
pub(super) fn command(name: &str) -> Option<&'static str> {
    Some(match name {
        "focus" => ". Bare `focus()` brings the session's window forward. `focus(id)` focuses the element. `focus(id, preventScroll=true)` forwards HTML's `preventScroll` on the web and skips the command's scroll-into-view in ancestor scrollers and the page on native hosts; subsequent caret scrolling and software keyboard avoidance when the keyboard opens or changes size still apply. tvOS and watchOS refuse the option at build time; macOS native menus and unrealized offscreen iOS grouped rows refuse it in the journal without scrolling",
        "setWindowAlwaysOnTop" => "; `setWindowAlwaysOnTop(flag)` selects the floating or normal window level on macOS. Spaces and full-screen behaviour belong to the window kind. Other hosts refuse this command (LLP 1178 D1)",
        "setWindowIgnoreMouseEvents" => "; `setWindowIgnoreMouseEvents(flag)` passes mouse events through the Mac window to the window beneath it. False returns mouse events to the window. Other hosts refuse this command (LLP 1178 D1)",
        "setWindowOpacity" => "; `setWindowOpacity(opacity, duration)` optionally animates over a nonnegative duration in milliseconds. Reduced Motion and the test clock apply it instantly. It draws the session's window at that opacity, 0 (unseen, still key and still hearing keys) to 1, as Electron's `BrowserWindow.setOpacity`: what an app's own quit hold does before it quits. The Mac's; iOS, Linux, Windows and the web refuse it in the journal (LLP 1069.010)",
        "setBounds" => "; `setBounds(DOMRect(x=…, y=…, width=…, height=…), animate)` places the session window in the display list's coordinates on macOS, Windows and desktop Linux (X11 positions and resizes; Wayland resizes and journals a positioning refusal). Width and height are positive. The change starts on the next main turn. Passing true animates it unless Reduce Motion or the frozen test clock calls for one step. On macOS, AppKit autosaves the resulting frame, including an app placement. Other hosts refuse the command (LLP 1178 D1)",
        "setAspectRatio" => "; `setAspectRatio(ratio)` locks a desktop window's content to that width-to-height ratio during live resize on macOS, Windows and desktop Linux. Zero unlocks it. Other hosts refuse the command (LLP 1178 D1)",
        "hideWindow" => concat!(
            "; `hideWindow()` puts the session's window away and keeps the app running. ",
            "Linux desktop windows and Windows require `keepRunning` in the host's window settings. ",
            "On macOS a one-window app can use it with `keepRunning` or a placed status item. ",
            "`exactPage().visibilityState` reads `hidden` and `persisted` reads `true`. ",
            "Bare `focus()` shows the window again and increments `restores`. ",
            "The host logs a refusal where the app cannot hide its window. ",
            "`close()` still ends the app (LLP 1133.025 D4)"
        ),
        "startViewTransition" => "; `startViewTransition()` cross-fades the whole window from how it looked before the action into the action's commit over 0.25 s, as the web's `document.startViewTransition()` with the root's default animation; it takes no argument. For a change that replaces most of the screen with no route of its own, such as a switch of the app's whole data set. The commit's own pushes and pops land in it without their own animation; a sheet or dialog it opens presents with its own. iOS runs `UIView.transition(with: window, options: .transitionCrossDissolve)`; a sheet the commit closes, or a dialog it closes with `close(id)`, slides out while what is beneath it cross-fades, and one that stays fades with the window. The Mac fades the window's content. iOS and the Mac fade under reduced motion too, as UIKit's dissolve does; the web, Android, Linux and Windows cut there. Android, Linux and Windows fade the window's last frame out over the commit, and the wasm web host cuts (LLP 1013.003)",
        _ => return None,
    })
}
