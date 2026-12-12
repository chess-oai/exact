surfaces: web, linux
agent: Claude Code, Claude Fable 5.2, with Gemini 4 Neon (agy)
task: the smoke failed on a call the host has no feature for

### Rough
Shelf's `reindex` calls `setAppShortcuts` on every host, as the example in the
quick actions design does. The web and Linux have no list of an app's own
shortcuts, and there the journal said `setAppShortcuts: refused:
NotSupportedError` at every reindex. The smoke counts every `refused` line, so
`bun scripts/smoke.mjs web --app shelf --app-only` failed on a line no change
to the app could remove: `@exact/quick-actions` has no status source to ask
first, and a Contract statement cannot read its outcome.

In Exact, a call that returns nothing now does nothing on a host its package
declares it absent on. The journal says `setAppShortcuts: not supported on
web, where each call does nothing` once, and Shelf's Contract is unchanged. A
call from `app.ts` still rejects with `NotSupportedError`.

### Lean in
One declaration, `unsupported` in the package's `exact.json`, decides this for
every package and host, so the app writes the call once.

### Needed
- quick actions: provided, rough (see Rough)

### Checkpoints
- driving the app (`exact.mjs agent`, `exact.mjs test`): rough (see Rough)
