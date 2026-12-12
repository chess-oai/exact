# @exact/global-shortcuts

Read `globalShortcut(id="fade", keys="Control+Alt+F")` to register a chord
while the resource has a reader. Declare the `device.global-shortcuts` grant.
Bind `globalshortcut` on the root to start fading the window and
`globalshortcutup` to restore it. Each action takes the shortcut ID and an
optional `GlobalShortcutEvent` with `id` and `keys`.

| Host | Press | Release |
| --- | --- | --- |
| macOS | Carbon chord, modifier pair, Right ⌘ or Right ⌥ | Yes |
| Windows | Registered hotkey | Unsupported |
| Other hosts | Unsupported | Unsupported |

Read `globalShortcutStatus().releaseEvents` before offering a hold action.
Check the registration's `registered` and `reason` before displaying it as
active. Withdrawing a held registration sends its reader a release.

On macOS, `keys="MetaRight"` binds Right ⌘ and `keys="AltRight"` binds
Right ⌥. Each fires on press and release. The monitor sees only modifier
changes, so Right ⌘ fires as part of ⌘C and Right ⌥ fires when someone types
a character with it. Windows returns `reason="unsupported"` for both codes.
Hosts without global shortcuts report `NotSupportedError` for the operation.

Like modifier pairs, these triggers require the Accessibility grant. A missing
grant gives `reason="not-allowed"`. For a modifier trigger, `registered: true`
means the permission gate passed and the system accepted the monitor. It is
not proof of delivery. Modifier triggers depend on the system delivering
modifier-flag changes to a global monitor, as measured on macOS 27.2.

Under the agent, `tap @ref` simulates a complete press. On macOS,
`tap @ref down` and `tap @ref up` let a drive inspect a hold between its edges.

## Outside pointer buttons (`globalPointer`)

Read `globalPointer()` while a recorder is active to observe listen-only pointer
button presses and releases delivered to other apps on macOS and Windows
(LLP 1133.025 D3a). Declare the separate `device.global-pointer` grant.

- **Admission:** `globalPointer` has `"origin": {"input": ["window", "shortcut"]}`
  judged once when a reader joins. A press in the app's shown window or a press
  of a registered `globalShortcut` opens it (including while the app's window is
  hidden). Launch, tools, timers, background wakes, ordinary device events, and
  data code are refused `NotAllowedError` (`person-required`).
- **Events:** Bind `globalpointerdown` and `globalpointerup` on the root. Each
  delivers a `GlobalPointerEvent` with `screenX` and `screenY` in LLP 1178 D2
  screen coordinates (matching `getPointerPosition()`), UI Events `button`
  (`0` primary, `1` middle, `2` secondary, `3`/`4` auxiliary), `altKey`,
  `ctrlKey`, `metaKey`, `shiftKey`, and monotonic `timeStamp` in milliseconds.
- **Evidence:** Both `globalpointerdown` and `globalpointerup` from a live
  `listening: true` subscription carry `"pointer"` input evidence for 5,000 ms
  on the session's clock (including while hidden).
- **Scope and lifetime:** Moves, wheel events, keys, and the app's own pointer
  input are excluded, and the observer never modifies or swallows events.
  Leaving the last reader or resetting the runtime stops the monitor/hook and
  drops unheard edges. Unsupported hosts fail with `NotSupportedError` (web
  builds refuse listed input rows with `web-listed-input`).
