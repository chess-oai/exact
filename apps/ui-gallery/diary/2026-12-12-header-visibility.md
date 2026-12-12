surfaces: ios
agent: Codex
task: Check that the range bar follows the header as it collapses and expands.

### Rough

After switching from Typography to CSS color spaces on an open Duo, the navigation bar shows the new title. Its large title still has the accessibility label "Typography". A plain UIKit app on iOS 27.1 shows the same mismatch after replacing the root of a navigation stack.

### Lean in

The navigation bar has the selected section’s name. It accepts touches while visible and stops when hidden, even though its accessibility frame stays in place.

### Needed

The visibility check needs to distinguish a hidden header from one showing a title with an old accessibility label.

### Checkpoints

The test checks the joint between the header and range bar at launch and after scrolling back to the top.
