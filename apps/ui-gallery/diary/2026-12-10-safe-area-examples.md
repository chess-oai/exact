surfaces: iOS, web
agent: Codex
task: Refine the safe-area examples and their foldable layouts.

### Rough

The fitted sheet needed a scroll view inside its measured content and inset strips outside the scroll view. Measuring the sheet with its inset strips inside the scroll content left the strips with no height.

UIKit can clip the old wrap of a native list subtitle for several frames after a fold narrows the cell. The list redraws multiline labels at the new width before UIKit animates the cell.

In portrait on the unfolded Duo, a hard scroll-edge effect over the range bar can blur the large title when it expands. UIKit's automatic effect keeps the title sharp in that posture.

### Lean in

The adaptive popover fills the allocation UIKit gives it. Its orange guides reach the edges of the presentation while the header and scroll content clear the insets. The panes draw the hinge from the native division region in window coordinates.

Both popovers lay out their scrollers inside the space UIKit gives them. The Keep popover's point dimensions request the size of the whole presentation.

The keyboard's translucent composer is a glass capsule around a transparent editor. The transcript reserves the composer's measured height, keeps its end in view during keyboard layout, and lets UIKit dismiss the keyboard interactively.

### Needed

- native sheet sizing and scroll: provided
- display hinge and pane safe areas: provided
- keyboard avoidance and translucent scroll edges: provided

### Checkpoints

- editing the safe-area examples: rough (fitted sheet sizing)
- iOS build: smooth
- driving the app: smooth on the iPhone Duo simulator
- web build and Safe Areas scenarios: smooth
