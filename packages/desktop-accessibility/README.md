# @exact/desktop-accessibility

Read the accessible role, name, frame and owning app of the desktop control at a screen point (LLP 1133.025 D1a).

Declare `device.accessibility` in the app's grants. On macOS, check `accessibilityStatus()` and call `requestAccessibility()` from a foreground button when the state is `prompt`; the system trust prompt opens asynchronously, and returning to the app refreshes the live status. Cross-app accessibility requires an unsandboxed macOS build. Windows reports `granted` without prompting.

`elementAtPoint({ x, y })` accepts a desktop CSS-pixel point from work started by a press in the app's showing window, a registered global shortcut's press, or a global pointer button edge (`origin: { input: ["window", "shortcut", "pointer"] }`, within five seconds for shortcut and pointer). The app may be behind the window receiving the click. A notification's tap, a wake, a tool, or another device event is refused with `NotAllowedError`.

```ts
import { elementAtPoint } from '@exact/desktop-accessibility';

const hit = await elementAtPoint({ x, y });
const control = hit.name ? `the ${hit.name} ${hit.role}` : 'the highlighted control';
const where = hit.app.name ? ` in ${hit.app.name}` : '';
const step = `Click ${control}${where}`;
```

The answer has `role`, `name`, a `frame` (`x`, `y`, `width`, `height` in desktop CSS pixels), and `app` (`name`, `pid`, plus `bundleId` on macOS or `processName` on Windows when available). Unmapped roles return `generic`. An unnamed control or a secure/password text field returns an empty `name`, and a hit control's own value is never read.

macOS queries `AXUIElementCopyElementAtPosition` in global points (primary display top-left origin, no backing scale) and reads `AXTitle`, then `AXDescription`, then the explicit `AXTitleUIElement` label (reading static text's `AXValue` only on that explicit label relation). Windows queries UI Automation (`IUIAutomation::ElementFromPoint`) on an MTA worker thread, converting between per-monitor physical pixels and the display layout of `getPointerPosition()`.

An untrusted macOS lookup or a refused caller fails with `NotAllowedError` (`"requestAccessibility first"` while `prompt`). A missing hit, owner or frame fails with `NotFoundError`. A failed hit test fails with `OperationError`.

In an agent drive, `prefer extension desktop-accessibility.elementAtPoint={...}` returns the scripted hit without querying another app whether or not an implementation is bound. Without a preferred value, an unbound drive fails with `NotSupportedError`. On macOS, `prefer permission.accessibility prompt` or `denied` exercises the setup path. Web builds refuse plans that import `elementAtPoint` (`web-listed-input`).

To highlight the hit on a captured window image from an in-app button (with `device.screen-recording` and `fs.write`), map `hit.frame` against the capture's `frame` and pixel dimensions:

```ts
const window = await getWindowAtPoint({ x, y });
const { captures: [shot] } = await captureScreens({ directory, window: window.handle });
const frame = shot.frame!;
const sx = shot.width / frame.width, sy = shot.height / frame.height;
const highlight = {
  x: (hit.frame.x - frame.x) * sx, y: (hit.frame.y - frame.y) * sy,
  width: hit.frame.width * sx, height: hit.frame.height * sy,
};
```

See the [capture recipe](../../docs/recipes/screen-capture.md) for capture grants and output directories.
