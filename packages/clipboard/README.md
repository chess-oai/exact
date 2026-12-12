# @exact/clipboard

On macOS, iOS, Android and Windows, foreground data code with the
`clipboard.probe` grant can call `await has("image/png")` to decide whether to
offer Paste Image. It checks which formats the clipboard advertises without
fetching data or showing a paste alert. On Android, the app must be in the
foreground with a resumed activity, window focus, an unlocked device and
clipboard access (probes issued while entering the foreground or resuming
before window focus wait for resume and window focus, rejecting if the
activity pauses, stops, detaches or never gains focus; a null description
rejects with `NotAllowedError` on Android 13 while a non-default display is
present and on Android 14+ for a virtual-device activity or while any virtual
device is active), and on Windows a live host window must be active in the
foreground with window-station clipboard access (probes issued while a resident
window is reopening wait until window activation settles), or the probe rejects
with `NotAllowedError`.
`await changeCount()` returns a string token. Compare tokens from the same
session for equality only. Android has no clipboard sequence number, and a
clipboard change listener counts as clipboard access, so there the token
changes when a probe finds a clip description (timestamp, MIME types, label,
extras) unlike the last one probed. An empty clipboard copied to and cleared
again between two probes keeps the earlier token. The agent probes its
session pasteboard by default. Other targets reject both calls
with `NotSupportedError`.

A Paste button sends a mutation whose data source declares `clipboard.read`.
Call `await readText()` for the first plain-text item or `await read()` for the
list of items. Pass `{ types: ["image/png"] }` or `{ types: ["text/plain"] }`
to `read(options)` to fetch only those MIME types; unrequested types are not
read or counted against the size budgets, and items with none of the requested
types are omitted. Each item has `types` and `getType(type)`. On Android, the
window needs input focus or the read rejects with `NotAllowedError`. For an
image copied from another app’s content provider, `await item.getType("image/png")`
returns a sanitized PNG under `app:/tmp/`. One item can also carry
`text/plain`. An empty clipboard gives `""` or `[]`. An image alone gives
`""` to `readText()`.

Each input image must fit in 64 MiB and 64,000,000 pixels. The returned text
shares a 1 MiB UTF-8 budget and the returned PNGs share 64 MiB. Exceeding a
shared budget rejects the read with `DataError`. A failed representation leaves
the others available in clipboard order. If the only image is invalid or
oversized, the read rejects with `DataError`. If it times out, the read rejects
with `NotReadableError`.

Provider calls share a 1.5-second deadline. Android can open four image
streams at once and decodes one bitmap at a time to bound memory. When every
open stalls, queued items get a share of the remaining time. A second image
read during the first rejects with `NotReadableError`. Provider-backed
`readText()` has four workers of its own. Inline text needs no worker.

`writeText` takes a string; `write` takes an array of `ClipboardItem`s of
`text/plain`, `text/html` and `image/png`. On Android the item's strings (the app's
name as the clip's label, plain text, HTML and any image content URI) must fit 256 KiB, counted as the larger of UTF-8
bytes and two bytes per UTF-16 unit, or the write rejects with `DataError`.
Android sanitizes HTML with a strict tokenizer that rejects, with
`NotAllowedError`, markup a browser would repair, and gives an HTML-only item
the text of its sanitized HTML. Android writes `image/png` (by `app:/` path up to
64 MiB or inline bytes up to 2 MiB, within 64,000,000 pixels, frame 0 of an APNG)
as a sanitized PNG served read-only through the host's unexported `Files` provider
(`clipboard/<name>.png`, bounded to 8 files and 128 MiB, oldest evicted), and writes
promised `ClipboardItem` data in call order across package writes, Contract `copyText`,
hosted `EditText` Copy/Cut, and canvas text-selection Copy.
`writeSupport()` and `writeSupportSync()` answer what a write may hold (`{ types, promised }`).
A later admitted write supersedes one still waiting, which rejects with `AbortError`
even when its data promise never settles.

An agent drive reads and writes the clipboard of its own session by default.

See the [clipboard reference](../../docs/reference.md#clipboard-images) for
writes, platform formats and the Apple paste permission (LLP 1133.006 D6–D7).
