surfaces: iOS
agent: Codex
task: Keep keyboard examples ready for input and verify distant focus jumps.

### Rough

A distant focus jump mounted the destination rows while the list still animated through the old viewport. A display recording exposed the blank frames between the two fields.

### Lean in

The input focus and keyboard overlap from the driver are enough to check which examples open the keyboard and whether their controls keep it up.

### Needed

- software keyboard and focus: provided
- grouped-list focus reveal: provided

### Checkpoints

- editing the keyboard demos: smooth
- iOS build: smooth
- driving the app: smooth for the keyboard scenarios
