surfaces: ios
agent: Codex
task: Compare the space above and below the content on the Extended Layout screen.

### Rough

With the Duo’s vertical bar, choosing “None” leaves just 34 points of usable height. The bar covers the next choice. A six-tab UIKit app on iOS 27.1 shows the same result. The view shrinks to 58 points, of which the status bar takes 24.

### Lean in

The controller’s vertical bar preference applies to one screen. With horizontal bars the same UIKit view spans the 504 points between them on the open Duo.

### Needed

This screen needs a bar above the content and one below to illustrate which edges the view extends under. Other screens can keep the system’s usual bars.

### Checkpoints

Choose “None”, “Top” and “All” on both Duo panels. The view should move between the bars while the text stays in place.
