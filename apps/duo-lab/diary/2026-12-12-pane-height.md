surfaces: ios, web
agent: Codex
task: Keep both panes scrollable when the Duo folds like a book.

### Rough

On the pushed screen in Authored mode, a scroll view with both vertical edges pinned and an automatic height grew to fit all its rows. Its bottom was at 5,681 points on a screen 669 points tall.

### Lean in

The fold test compares the bottoms of both panes with the end of the hinge line. That caught the overflow even though the first rows looked right.

### Needed

Side by side, both panes need the full height of the route. In the laptop posture the lower pane still needs to stretch from the fold to the bottom.

### Checkpoints

The fold test checks the pushed screen in the book posture and the join between the panes in the laptop posture.
