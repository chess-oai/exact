# The Android reader

The Kotlin reader replays the Rust host’s paint operations on Android’s Canvas (LLP 1076 §3.3, LLP 1115.001
D2). `host/painted` runs the app on ARM64 and x86-64 Android, lays out its text and records the stream in
`canvas.rs`. The reader uses a `RenderNode` for each row, scroller and animated layer, hardware bitmaps for
pictures, and `drawGlyphs` for the glyphs Rust shaped. On Android 10 and 11 it draws their outlines. The app
defines the reader’s JNI methods in `dev.exact.canvas.Native` through `exact_painted::canvas_jni!(Data)`. The
stream and JNI calls are unversioned, so the reader and Rust host build from the same commit. The build checks
this pairing (LLP 1159.002): Gradle runs without file watching, so an edit it was not told of is still read,
and the APK is refused when the library it packaged does not load what the one the build staged loads. A pair
that slips past both shows as one line in the log, `exact canvas: unknown op …; the frame stops here`.

| | |
|---|---|
| `canvas/` | the reader, an Android library, package `dev.exact.canvas`: `ExactActivity`, `ExactView`, `Native`, `Player` (the replay), `Owner` (exact2 on a thread of its own), `Layers`, `Natives` (hosted views), `Fields` (the app's text fields, each an `EditText`), `Surfaces` (the top layer's windows: a `Dialog`, a `PopupWindow`), `Bars` (the top app bar and the navigation bar, each a view over the page), `Keys`, `Scrolling`, `Device` and `Palette` (what the device says), `Requests` (what exact2 asks of it), `ExactForma` (`Forma.kt`: a native view's design tokens by name, LLP 1121 D12) |
| `app/` | the shell: one activity over the reader, packaging the app that `-Papp=<name>` names |
| `gradlew`, `gradle/` | the Gradle wrapper (9.8.0), committed. Its jar is Gradle's own (sha256 `238e777f…`, as services.gradle.org publishes it) and the distribution's sha256 is pinned in `gradle-wrapper.properties` |

The app defaults to minSdk 31 (Android 12). Set `host.android.minimumOS` to `"10"` for minSdk 29 (see "Android
10 and 11"). The shell targets SDK 36, compiles with SDK 37.2, AGP 9.4.1 and Kotlin 2.4.10, and defaults to
`arm64-v8a`. It uses Views without Compose, AppCompat or Material. Release builds run R8 with resource
shrinking (`isShrinkResources = true`, preserving dynamically looked-up host resources in
`app/src/main/res/raw/exact_keep.xml`) and filter packaged resource locales (`androidResources.localeFilters`)
from `strings/<locale>.json` plus `en` unless `host.android.locales` overrides the list (`[]` keeps all
library translations). Jetpack WindowManager supplies the activity's fold. A half-open hinge reports
`devicePosture="folded"`. A separating hinge gives the window two columns or two rows, even when flat. See the
[foldables recipe](../../docs/recipes/foldables.md).

The Android reader displays `image` sources from HTTPS URLs (LLP 1011 §2).

An `iframe` with `sandbox`, including `sandbox=""`, is refused before a WebView is created or navigated. The
log names `iframe <id>: sandbox is unsupported on Android`. Adding `sandbox` destroys the frame's existing
WebView.

A frame whose renderer ends, by a crash or because Android reclaimed it, keeps the app running: its WebView is
destroyed and a new one silently reloads its `src` (LLP 1020 D2); a kept partition's frame (`FrameBrowser.kt`)
reports the end and reloads what it showed as LLP 1020.002 D2 has it. The log names `iframe <id>: the page's
renderer crashed; loading its src again`. The frame reports `load` for completed documents, including error
pages. AndroidX's navigation listener identifies each document separately. With web messaging, the reader
observes the document's load from document start when available, or from the main-frame commit on older
providers. The reader also checks readiness after finish callbacks and waits for a committed network error
page to load. On providers that lack both a navigation listener and document-start scripts, such as WebView
91, a guest can navigate from its load handler before the commit-time probe runs. If the provider also omits
the outgoing document's finish callback, the reader misses that document's load. A pooled WebView waits for
its own silent cleanup before it can be reused.


## Reference guides

Detailed reference sections live beside this README:

- [PACKAGING.md](PACKAGING.md) — Building an app, shared elements, TypeScript data modules, module
  implementations, and the locked Maven Gradle graph.
- [REQUESTS.md](REQUESTS.md) — The channel out, all request kinds, detached-activity handling, live
  activities, sound diagnostics, haptics, Sharesheet, and file inputs.
- [HOSTED-VIEWS.md](HOSTED-VIEWS.md) — Pickers and hatches, Kotlin data modules, Compose module views, hosted
  input and lifecycle, and text fields.
- [PRESENTATION.md](PRESENTATION.md) — The top layer (alerts and menus), sheets and route motion, the bars,
  and accessibility.

## Where it came from

The benchmark lane wrote it outside this repository. These are the files of
`expo-build-1000:~/bench/lists/exact-v11/android/canvas` at commit `c30c683` (2026-10-11). That repository has
no remote, and its history (55 commits) is not imported: for why a line is as it is, `git log --
android/canvas` there.

What changed on the way in, one commit each:

- `ExactCanvas.kt` (2,299 lines) is `Native.kt`, `Player.kt`, `ExactView.kt` and `ExactActivity.kt`: code
  moved by line range, not rewritten. `Player` is `internal` where it was file-private.
- The benchmark's driver is cut out (below). Its module (`:bench`: `Driver.kt`, `Feed.kt`) and its five apps
  are not here.
- The package is `dev.exact.canvas` (it was `dev.exact.bench.exactcanvas`), in Kotlin and in the JNI's
  function names.

## Driving the reader (LLP 1107 D1)

bun scripts/agent.mjs android --reader --app shelf --storage s1 "clock data" tree "tap add-book" \ "type
add-title Emma" state "screenshot out.png" bun scripts/agent.mjs android --reader --app shelf --test
apps/shelf/app.test.contract

drives the app the reader shows, on a phone over adb, by the Linux host's own protocol: no second one.
`--reader` takes the APK `agent-android.mjs build <app> --apk` made (`EXACT_ANDROID_BIN=<apk>` names another),
installs it, launches it under a driver and speaks the agent API's JSON lines to it. `ANDROID_SERIAL` picks
the phone, and `--variant <name>` the variant's package, as it did to the build; an APK built as another
package is refused.

`bun scripts/agent.mjs android --live --app <app> "tap <target>" "perf frames live 1000"` drives the reader on
platform time with layer playback enabled. `clock` is refused. Use `perf frames live <ms>` to keep the app
open while the animation plays. Start `adb shell screenrecord /sdcard/exact-motion.mp4` in another terminal
before running the drive. Stop the recording with Ctrl+C and copy it with `adb pull /sdcard/exact-motion.mp4`.
Set `ANDROID_SERIAL` for both terminals if more than one device is connected. A live drive reports activity
and foreground-service changes through `exactPage().frozen`.

Before launch the driver reports a focused Android permission dialog on stderr, leaving JSON stdout unchanged.
It reads only window focus lines on Android 10 and later, and reports a dialog even if the read fails after
returning its focus line. If the read fails without a dialog or omits focus, it logs the error and continues
launching. State replies pass through unchanged. The carrier clears the app's task, but a permission dialog in
another task can survive. If it covers the app, dismiss it on the device and retry. The drive does not grant
or revoke permissions or stop the permission controller.

**How a line crosses.** The shell's activity attaches an `AgentDrive` at the reader's driver seam (below) when
its launch says `agent=<name>`: a socket of that name in the abstract namespace, served only to adb's own user
(shell or root: any app on the phone can reach an abstract socket). adb forwards it; the carrier's process
(`agent-android.mjs relay`) carries lines between `agent.mjs`'s stdio carrier and the socket. Each request is
one call, `Native.agent(line)`, on exact2's thread, into `host/painted/src/canvas/agent.rs`. A live drive uses
the window handler and publishes through the reader's normal frame path. The drive's `EXACT_AGENT` and
`EXACT_AGENT_*` (its store, epoch, locale, seed and fetch faults), and a `--url`'s `EXACT_DEV_PLAN`, reach the
app as `x_<name>` launch extras. `EXACT_AGENT=1` and `EXACT_AGENT=live` enable the carrier in development
builds (LLP 1069.007 D2).

**What the reader adds to the headless handler in a default drive:**

- *Its paints reach the reader.* The handler paints as it goes, each paint a stream that defines faces,
  pictures and rows the next ones draw with, and the recorder kept one finished stream. A stream finished over
  one the reader has not taken is now queued while a driver holds the host, and `Native.frame` hands the
  reader the oldest first.
- *What it painted was displayed.* A display admits a touch only on what its last displayed frame showed, and
  the handler's paints are not displayed frames: after each request the host takes one display turn, so the
  next request can tap what this one made.
- *Clock ownership.* The drive starts on the runner's clock. Clock requests and synthesized contact holds
  advance it.

**Frame timing** (LLP 1079.000 §6.2). In a driver launch, `perf frames health` and `report` read
`exact.frame-health.metrics/2` and `exact.frame-health/2`.

- `app` (`exact-app-choreographer`) times an Exact thread callback from vsync until the main thread ingests
  its stream. `FrameData` supplies the period and deadline on Android 13+. Older systems use display refresh
  and the next vsync. A stream behind eight others loses its work measurement (`work.lost`).
- `window` (`android-frame-metrics`) measures drawn window work from intended vsync through
  `FrameMetrics.TOTAL_DURATION`, including reader scrolling and layer playback. This source records work only
  when the window draws and supplies no frame intervals. Android 12+ supplies `DEADLINE`. On earlier releases
  lateness is unknown. A GPU SurfaceView can draw outside the window. Neither source observes presentation.

The virtual driver clock records no frames. `perf frames capture start [ms]` lends the display the clock until
`capture stop` or expiry, then the driver resumes at that time. During a lease, clock operations are refused
and contact holds use real time. `perf frames live <ms>` reads both sources over one lease. In `--live`, the
display always owns time. Both sources identify `platform-clock`, `virtual-clock`, or `lent-wall-clock` in
`coverage.liveAgent`. Production bakes omit these driver measurements.

For individual GPU canvas draws in a normally launched development or release app, use the [Android canvas
trace](../../game/README.md#android-canvas-draws).

**The operations**, each tried on a Pixel 10 Pro XL with Shelf:

| Operation | On the reader |
|---|---|
| `tree`, `state`, `logs`, `layout` | answered by the handler as on Linux; `layout` is in points, in the page the reader placed (the viewport the system's bars and the keyboard leave) |
| `tap <target>` | the presenter's addressed press, as on Linux: it is not a touch through Android's input, so the reader's own gesture code (its slop, its long-press timer, a field's touch) is not what is tested. A row of an open alert or menu is chosen by its authored node, and so is what a bar stands for: a header's button, a tab, the Back control the Up arrow stands for ("The bars", below) |
| `tap <target> contextmenu` | runs a long press on the nearest node with a `contextmenu` handler or `contextPopover` (`Presenter::long_press`); a handler needs no popover |
| `type <target> <text>` | sets the field's value through the presenter; the hosted `EditText` then shows it, focused, with its keyboard up. Not typed through the keyboard: nothing composes |
| `clock data`, `clock settle`, `clock +<ms>` | as on Linux. A default drive samples authored motion in the engine with `lower=0`. The reader plays flings, the keyboard's slide and a `Dialog`'s fade on platform time. A `--live` drive refuses `clock` and plays layers on platform time as well |
| `screenshot <png>` | the device's own picture (`screencap`), taken 400 ms after the operation before it so the reader has drawn: the whole screen, bars and keyboard included, in device pixels. `window` changes nothing; `over … every …` is refused |
| `prefer` | the handler's: it changes what the app is told (`prefers-color-scheme light` turned Shelf light on a phone in night mode), not the phone's settings |
| `perf` | the runner's table by plan site. `perf frames health`, `report`, `capture` and `live` read the reader's own frames in the Apple host's formats (above, "Frame timing"); `perf frames track` answers unavailable |
| `fail fetch`, `pass fetch`, a test's `reload` | work (Shelf's tests use them) |
| `check` | observes the presented boxes, text fit, Material 48 dp targets, overlaps, bars, keyboard, safe area, fold, contrast and cards (`agent android check [light\|dark\|both]`), judged by `scripts/agent-check.mjs` against the device's `screencap` |
| `verify android` | runs tests, checks each screen light and dark and at largest text size (`fontScale 2.0`, `32 dp`), reads `tree --ax`, reloads each test's end screen on its route and store, and runs the live real-touch scrolling probe (`host/android/feel/`, `ScrollFeel.kt`) on long first-screen lists |
| Launch options | `--plan` selects a local plan and `--url share:?…` claims a share at launch. A test's `at` and a local route URL are the launching intent's data (`am start -d`), which the reader boots at as a link's location (`ExactActivity.launchUrl`). The reader refuses `--world`. It runs at the phone's size, so it refuses `--size` and skips tests that name a size (`--headless` takes one). `resize`, a drag and a wheel were not tried |
| `tree --ax` | the reader's own answer ("Accessibility", below): what Android has for the window in front, joined to the views |

Shelf's own tests (`apps/shelf/app.test.contract`, eleven) pass on the reader. They found three things on the
way, each fixed where it was: a value the app sets that a field's keyboard would not admit ("12.5" in a number
field) crashed the reader (below, "Text fields"); the driver's `reveal` before a tap refused a row of an open
alert as not on screen; and `tap … contextmenu` was refused as a popover though this host presents one.

**What it costs.** The handler was dead code in an app's library and is now reachable from `Native.agent`:
0.52 MB more in `libexactcanvas.so` for every app (Shelf's 19,717,432 bytes before it, 20,241,592 after).
Nothing of it runs unless a driver asks, and cold start with it is the table's above.

A drive refuses an APK older than its sources, naming the build (the record beside the APK, above), and
installs it only when the device does not already hold the same bytes. Without `ANDROID_SERIAL`, several ready
adb entries count as one phone only when all report the same nonempty `ro.serialno` and secure `android_id`,
and contain at most one `ip:port`, one matching `adb-<serial>-…._adb-tls-connect._tcp` name and the USB serial
itself, with no `emulator-*` ids. The driver prefers `ip:port`, then USB. A lone mDNS entry works too. Any
other combination or an unreadable identity requires `ANDROID_SERIAL`. Not built: a drive leaves the phone's
night mode, font scale and locale as they are (`prefer` tells the app, not the phone); and a touch through
Android's own input (`adb shell input`, or a `UiAutomation`) is still the only way to test what the reader
does with a finger.

The reader transfers the launch environment through JNI before booting Rust. This also reaches the library's
libc on an emulator using ARM translation, where Android's `Os.setenv` can update a separate environment.
Production builds ignore driver extras as before.

## Attaching a driver

The reader drives nothing by itself. A benchmark, or a test, that scrolls and taps an app from outside
subclasses the activity:

```kotlin
// In the benchmark's own module, which depends on this project's `:canvas`
// (settings.gradle.kts: include(":canvas"); project(":canvas").projectDir = file("<exact2>/host/android/canvas")).
open class BenchActivity(private val key: String) : ExactActivity() {
    override fun drive(scroll: (Float) -> Unit): Drive {
        val driver = Driver(this, key, scroll)
        return Drive { driver.contentReady() }
    }
}
```

`drive` is called once in `onCreate`, where the reader used to construct the benchmark's `Driver` (the host
has begun to boot, the view is not made yet), with the call that scrolls the feed by a distance in pixels
(`ExactView.scrollBy`, `Native.scroll`: the scroller under the viewport's centre, or the one a finger last
moved). The `Drive` it returns is told once, after the first frame following successful startup, even when the
page is empty or only bars draw. The default returns null.

Without a driver the activity no longer does what `Driver` did: show over the keyguard, turn the screen on,
keep the screen on, ask for a 120 Hz display mode, and call `reportFullyDrawn()`. The shell's manifest asks
for none of them either, so a benchmark that runs on a locked phone declares them in its own.

An app's files (the copied assets, what the app stores, the fonts it writes) are in the app's own files
directory, which Android keeps encrypted until the phone is first unlocked. The benchmark kept them in
device-protected storage so that it could run before that; a benchmark that still must run on a phone nobody
unlocked needs a reader that does so, which this one no longer is.

## Scrolling: who owns what (LLP 1115.001 D7.1 to D7.3)

A finger scrolls. The gesture and its physics are the reader's (`Scrolling.kt`), made of the platform's own
classes and nothing imitated: the system's touch slop and fling velocities (`ViewConfiguration`),
`VelocityTracker`, `OverScroller` for the fling, the stretch `EdgeEffect` at the ends, and for the indicator
the scrollbar a `View` draws and fades by itself. The reader has no dependency for it. exact2 recognizes no
scroll: its side is `host/painted/src/presenter/scrollers.rs` and `canvas/scroll.rs`.

**The reader moves the scroller, at once, and exact2 catches up.** A scroller whose rows the stream keeps in a
node of their own (a group: ops 20 and 21) is translated on the UI thread in the frame the finger moved.
exact2 is told how far, mounts and retires rows behind it, and its next stream draws the rows where it then
has them; the reader places the node by the difference. This is what a driver's `scroll` always did, now for
the scroller under the finger.

Nine calls cross between the reader and exact2.

| Call | Direction | What it says |
|---|---|---|
| `Native.under(x, y, tool)` (`CanvasHost::under`, `Presenter::reader_under`) | reader asks, at a touch's down | Which scrollers are under the point, innermost first, then the page itself where the document is larger than the viewport (id 0). For each: its id, the axes it takes a drag from here on, its revision, its offset, its farthest offset and the box it shows in. The reply includes the physical scroll directions the supplied tool's gestures and `touch-action` claim at the hit, and names the hosted text field under it. A reorder grip in a list keeps an allowed vertical direction open for scrolling until Android recognizes its long press. A grouped grip can lift in either direction. |
| `Native.scrolled(id, dx, dy, rev)` (`CanvasHost::scrolled`, `Presenter::reader_scrolled`) | reader tells | It moved scroller `id` by that much, knowing revision `rev` of it. exact2 clamps the move to the scroller's travel |
| `Native.scrollDrag(id, ended, vx, vy, rest, restX, restY)` (`CanvasHost::drag_began`, `drag_ended`; `presenter/scroll_drag.rs`) | reader tells | A finger began dragging scroller `id`, at the drag's first move of it (each scroller the drag moves, an outer one the hand-off reaches too); or let go of it, before the fling's first frame, with `VelocityTracker`'s velocity (px/s, positive as the offset grows) and where the scroller will rest (`OverScroller`'s end, or where it is when nothing is thrown). The app hears `scrolldragstart` and `scrolldragend`. From the start the scroller's moves owe no `scrollend` until the lift with nothing thrown, or until the fling stops |
| `Native.refresh(id)` (`CanvasHost::refresh`, `Presenter::reader_refresh`) | reader tells | A pull to refresh of scroller `id` was let go of past its threshold: the app hears `refresh` |
| `Native.flingEnded(id)` (`CanvasHost::fling_ended`, `Presenter::reader_fling_ended`) | reader tells | The fling a drag of scroller `id` threw stopped: at rest, caught by a finger, or ended by the app's scroll. Its `scrollend` is due now |
| `Native.scrollers()` (`CanvasHost::scrollers`, `Presenter::reader_scrollers`) | exact2 tells, with each stream | The scale of the stream it describes (`Native.streamScale()`), then each scroller’s id, flags, revision, current offset in points, recorded offset in pixels, and farthest offset in points. Null when nothing of it changed; a scroller it leaves out is gone, and the reader forgets it |
| `Native.driven()` (`CanvasHost::driven_feed`, `Presenter::reader_driven`) | exact2 tells, with each stream and after a driver's `scroll` | The feed a driver's `scroll` moves, which `Native.scrollers` leaves out from that scroll on: its id, its logical offset down in points, where the last delivered paint drew its rows in pixels, the least and greatest offset down in points, and the vertical claim displacement in points (0 when unclaimed). The reader places the scroller's rows using the claim-adjusted pixel at `Native.streamScale()` and its layers at the logical offset, keeps the statement for a row made later, and clamps the next driver scroll to that travel until exact2 says where it stopped. Null when there is none, or it is the page |
| `Native.painted()` (`CanvasHost::painted`) | exact2 tells, with each paint or `SHIFT` stream | Each scroll group's logical offset across and down in points for the stream `Native.frame()` just delivered (captured when each recording finishes, or current for a `SHIFT`). The layers that follow a scroller start from there without losing sub-pixel precision, as exact2 sends their tracks again only when the tracks change. Null when the stream had no groups |
| `Native.streamScale()` (`CanvasHost::stream_scale`) | exact2 tells, with each publication | The scale the stream `Native.frame()` last delivered was recorded at, which its translations and the pixels of `Native.scrollers` and `Native.driven` are in. A stream a driver queued before the window's scale changed keeps its own; a `SHIFT`'s is its paint's, as a new scale paints first; before any paint is delivered, the host's own. The reader's moves are in the window's pixels, which exact2 divides them by: a window change ends the owner's step, so exact2 takes each move in the window the reader sent it in |

**Who is the authority.** While a drag or a fling runs, the reader: exact2 takes each move as told. A scroll
the app makes goes the other way (a `scrollTop` or `scrollLeft` write, `scrollIntoView` of an element,
`scrollBy`, a field kept above the keyboard, a list a reorder drags along): exact2 sees the offset is not
where the reader's moves left it and moves the scroller's **revision** on. The reader then takes the offset
told and ends the fling that was moving that scroller; a move it had sent under the old revision is dropped in
exact2. A virtualized list's own correction of its offset (rows that turned out taller than their estimate) is
not such a scroll: what shows stays where it is, the revision stands and a fling goes on.

**Whose a touch is.** The reader records the `touch-action` policy before dispatching `pointerdown`. The
finger's first crossing of touch slop tests its physical scroll direction. Finger movement to the left
corresponds to `pan-right`, including in right-to-left layouts. A claimed direction stays with Exact. A
permitted direction starts a drag if a scroller takes that axis. The reader sends a cancel to Exact, which
ends its press and pointer delivery. The owner keeps the drag through reversals. If that axis has no scroller,
the page keeps hearing moves and the perpendicular axis can still cross slop and choose an owner.
`Native.touch` marks the crossing sample in view pixels. An unowned crossing can begin an authored `pan` and
disarms a plain press. A lift that first crosses slop disarms the press. When a later sample takes over a
batch, earlier moves reach the page or its hosted view before cancellation. A zoom pan needs scroll travel
along the crossing axis, so a fitted scroller can still pull to refresh.

When Exact answers the down, the reader replays any intervening moves, additional fingers and lifts in order
(`Scrolling.next`, `caughtUp`). A hosted field that held the touch gets each held event after the scroll has
seen it, so a field that asks to keep its touch keeps it and one the scroll takes is cancelled where it is. A
touch that ends before its answer while the next one comes down is taken when its answer comes, from its down
to its end, the later touch set aside meanwhile, and a fling it throws stops where the later touch came down.
A touch whose activity stops, or whose view leaves its window, before the answer is forgotten: nothing scrolls
or flings for it after.

A finger that lands on a list while it flings stops it and has it, as on the platform's lists, and exact2
hears nothing of that touch.

**Nested hand-off.** The drag belongs to every scroller under the finger that scrolls on its axis, innermost
first. Each move goes to the innermost; what it cannot take, because it is at its end, goes to the next one
out, and so on to the page. A fling hands off the same way, frame by frame. An `overscroll-behavior` other
than `auto` ends the chain at its scroller. What no scroller can take stretches the edge of the innermost one
that has a node.

**Pull to refresh** (`Refresh.kt`, LLP 1115.001 D12). A scroller with a `refresh` handler is Material 3's pull
to refresh, Compose's `PullToRefreshBox` with its default indicator, short or empty too (exact2 gives it to
the reader as scrolling up and down whatever its range, as UIKit's scroll view with a refresh control always
bounces): a downward drag at the top that no scroller of the drag takes pulls, instead of stretching the edge,
a 40 dp disc (`surfaceContainerHigh`, elevation 3 dp) down from the scroller's top at half the finger's way,
with tension past the 80 dp threshold, and its arc and arrow (`onSurfaceVariant`) grow with the pull. The list
stays where it is. The finger's way back takes the pull back first, and on past it the drag scrolls and flings
as any other. Let go past the threshold, the reader sends `refresh` (`Native.refresh`,
`Presenter::reader_refresh`) and the disc settles at the threshold and turns as Material's indeterminate
indicator does while the app's `refreshing` is true (the statement's bit 5); it goes back up when `refreshing`
ends, or 350 ms after the release when the app never set it, as the iOS host ends UIKit's control. Short of
the threshold, it goes back up. A pull while `refreshing` is true stretches the edge, and `refreshing` with no
pull shows nothing, as on iOS. Under "remove animations" the disc moves at once and its arc stands still.

**The keyboard** (`Dismissal.kt`, LLP 1115.001 D12). A drag does to the software keyboard what the first
scroller it moves (or, while it moves none, whose edge it stretches) says in `keyboardDismissMode` (bits 6 and
7 of its flags). Unsaid, nothing, as the platform's lists leave the keyboard up. `on-drag`: as the drag
starts, the focused field lets go of the focus (the app hears a blur) and the keyboard goes. `interactive`, up
and down: once the finger reaches the keyboard, the keyboard follows it, moved by the platform's control of
the IME's inset animation (`controlWindowInsetsAnimation`, Android 11 and later); at the lift it goes, and the
field lets go of the focus, when the finger was moving down or had pulled it more than half away, and comes
back otherwise. The page is laid out for where the keyboard ends, not each step of the follow. Before Android
11 the finger reaching the keyboard puts it away. UIKit's `on-drag-with-accessory` and
`interactive-with-accessory` are `on-drag` and `interactive` here: Android shows no accessory bar over its
keyboard.

**The ends and the indicator.** The stretch is `EdgeEffect`'s own: it stretches the `RenderNode` it is drawn
into, so while an edge is stretched the scroller's rows are drawn through a node the size of its box
(`Scrolling.record`). `scrollbar-width="none"` suppresses the indicator, including after a live style change.
The page follows the root's setting. The indicator is a `View` over the scroller's box that draws nothing but
the scrollbar `View` gives a view that scrolls, with the theme's thumb, shown as the scroller moves and faded
by `View`.

**Scroll snap** (LLP 1008 §9): with what is under a touch, exact2 tells the reader each scroller's snap areas
as the offsets they rest at (`presenter/snap.rs`, `reader_snaps`). When the finger lifts, the drag's innermost
scroller rests where `snapRest` picks from where the platform's fling would have left it (a fling, at the
platform's minimum fling velocity or more, reaches at least the next position its way from where the drag
began), and settles there in ViewPager's time with its quintic ease. At its end and flung on past it, the
fling goes on to the scrollers outside. A virtualized list tells the rows it has not mounted up to 64 either
way of its offset; at the release the reader asks for those around the projection and the first unmounted
`always` row on the way (`Native.snapsAround`) and aims the settle again; a `proximity` list that the rows it
told leave free flings as the platform does, and the answer may still snap it. An answer for a touch that
ended, or for a list the app has scrolled since, is dropped. A commit that moves the area a scroller rests on
does not move the scroller: its offset is the reader's.

**The feed** is no longer one scroller chosen once at the viewport's centre. It is the scroller a finger last
moved up or down, or the one a driver's `scroll` found under the centre (found again when its node is gone);
it is what exact2 times its collection passes for and what the reader's row heuristics follow (`Native.feed`).

Not built of D7:

- **A scroller with no node of its own does not move at once** (D7.2). The recorder gives a node only to a
  scroller that scrolls up and down, has rows, and is not itself inside another scroller's row. A list that
  scrolls sideways, a scroller nested in a list's row, and the page itself are drawn inside their
  surroundings, so they move when exact2's paint arrives; the frame waits up to 2 ms for it, as it does for a
  drag's moves. They have no stretch at their ends either. Giving each a node needs the recorder to open a
  group inside a row's recording.
- A sheet and its list do not transfer ownership during a contact
  ([Sheets](#sheets-and-route-motion-llp-1115001-d10-d12)). A hosted `EditText` takes part as a child of a
  ScrollView does (below).
- A mouse's wheel and a trackpad do not scroll (`onGenericMotionEvent`), and nothing scrolls for TalkBack.
- A pressable under the finger shows its press at the down, not after the platform's tap delay, so a row may
  flash as a scroll starts.

## The device's colours (LLP 1115.001 D4)

An app's colour roles (`Canvas`, `-exact-secondary-label`, `AccentColor` and the rest, LLP 1095) are the
device's Material 3 colours, light and dark, from its dynamic palette. Nothing is tabled: the reader resolves
them on the device and tells exact2, which reports them through the door the Apple host reports its own
through (`roles::set_reported`).

**What the reader resolves** (`Palette.kt`): twelve Material roles under each scheme, with the platform's own
resources and no library. From Android 14 the platform has each as a colour of its own
(`android.R.color.system_primary_light`, `system_surface_container_high_dark`, …) and nothing is derived.
Android 12 and 13 have only the tonal palettes, so each role is the tone Material's scheme gives it:

| Role | Palette | Tone, light | Tone, dark |
|---|---|---|---|
| `primary` | `system_accent1` | 40 | 80 |
| `onPrimary` | `system_accent1` | 100 | 20 |
| `secondaryContainer` | `system_accent2` | 90 | 30 |
| `surface` | `system_neutral1` | 98 | 6 |
| `onSurface` | `system_neutral1` | 10 | 90 |
| `onSurfaceVariant` | `system_neutral2` | 30 | 80 |
| `surfaceContainerLow` | `system_neutral1` | 96 | 10 |
| `surfaceContainer` | `system_neutral1` | 94 | 12 |
| `surfaceContainerHigh` | `system_neutral1` | 92 | 17 |
| `surfaceContainerHighest` | `system_neutral1` | 90 | 22 |
| `outlineVariant` | `system_neutral2` | 80 | 30 |
| `error` | none: Material's baseline error | `#B3261E` | `#F2B8B5` |

A palette has a swatch for tones 100, 99, 95, 90, 80 … 10 and 0 (`system_neutral1_100` is tone 90). A tone
between them (98, 96, 94, 92, 6, 12, 17, 22) is the palette's colour at that lightness, which the platform
computes (`ColorStateList.withLStar`).

**The call.** `Native.colors(IntArray)` carries 36 light roles and then 36 dark roles in ARGB, followed by the
float bits of the system contrast level and, from Android 12, eleven swatches and the light and dark palette
keys for each of primary, secondary and error (zero where unavailable). The roles are in the order of the
table (`presenter::Material`). Told before the host boots, so its first frame is in them, and again whenever
what the reader reads is not what it last told: each time a reader is made (the activity made, or started
after a stop) and on every configuration change. A new wallpaper changes the palette; the activity does not
declare that change (`assetsPaths`), so Android makes it again and its reader, adopting the host that runs,
tells the new palette. Both schemes are always told: night mode chooses between them in exact2.

**Which of Exact's roles is which** is exact2's to say, in `host/painted/src/presenter/palette.rs`, which has
D4's table and the four rows it adds. A report paints the page again; a role D4 leaves out (the system hues
but red and blue) keeps its table pair.

**One accent.** A control, a field's focused indicator and a filled button paint in the node's `accent-color`
where it sets one, else in `AccentColor`, with `AccentColorText` drawn on it (a check, a switch's thumb, a
filled button's title): the device’s `primary` and `onPrimary`, or the design’s `AccentColor` with its
`AccentColorText` or else the ink that reads on it. Desktop Linux keeps the painter’s blue when no palette is
reported. The root’s `accent-color` supplies the RGB seed for the bars’ Material tonal-spot scheme at the
device’s contrast level.

**A design's accent seeds the scheme** (LLP 1115.001 D4). Where the app's design says `AccentColor`, the
presenter replaces the reader's palette with Material's tonal-spot scheme from it (`SchemeTonalSpot`, Material
Color Utilities), light from the accent's light value and dark from its dark one, at the device's contrast
level: every role, and the bars' swatches from the light seed's palettes. A role the palette maps is no seed.
A root `accent-color` tints the controls and seeds the bars (above) and leaves the rest to the device. Not
reached: home-screen widgets, the launch window, the pull-to-refresh disc, the framework's date and time
dialogs, and a paragraph's selection highlight, handles and toolbar read the device's resources, and the
Compose date and time pickers take only the primary roles of an accent a node writes.

**An icon button is Material's** (D9; `host/painted/src/paint/icon_button.rs`): a button holding a symbol and
no title is a round 40 dp container round a 24 dp icon (the `icon-button-` rows, Compose Material 3 1.4's
`SmallIconButtonTokens`), in a 48 dp touch target. Its `buttonStyle` picks which: unsaid or `plain` the
standard `IconButton` (no container, in `onSurface`), `tinted` the `FilledTonalIconButton`, `filled` the
`FilledIconButton`, any other said style the `OutlinedIconButton`. With an `aria-pressed` it is that button's
toggle (`IconToggleButton` and the rest), in `IconButtonDefaults`' checked and unchecked colours. The oracle
draws it beside Compose's as the `icon-button`, `icon-button-tonal`, `icon-button-outlined` and
`icon-toggle-checked` specimens.

**A labelled button is Material's** (D9; `host/painted/src/paint/text_button.rs`): a 40 dp pill at least 58 dp
wide, its title in label-large, padded 24 dp across (`ButtonDefaults`, the `filled-button-` rows). Its
`buttonStyle` picks which: `filled` and the prominent styles the filled `Button`, `tinted` the
`FilledTonalButton` (`secondaryContainer`), `plain` and `borderless` the `TextButton` (no container, the title
in `primary`, padded 12 dp), anything else, unsaid included, the `OutlinedButton` (a whole-pixel
`outlineVariant` line round a title in `onSurfaceVariant`). A symbol beside the title is 18 dp and 8 dp from
it, its side padded 16 dp, or on a text button 12 dp with the title's side 16
(`ButtonDefaults.…WithIconContentPadding`). Disabled, each takes `ButtonDefaults`' disabled colours. The
oracle draws them beside Compose's as the `filled-button`, `outlined-button`, `tonal-button` and `text-button`
specimens, with a disabled filled and tonal one, and `filled-button-icon` and `text-button-icon` with a
symbol.

**A press is Material's ripple** (D9; `host/painted/src/paint/ripple.rs`): on a button, a segment, a field
that opens something, a checkbox, a radio and a switch (in the 40 dp circle round the mark or thumb, from its
middle), a list's row and any other node that presses (a `press` or a link's `href`) with no pressed look of
its own (`:active`, `-exact-press-scale`, `pointerdown`). In what scrolls it waits the platform's tap timeout,
100 ms, so a touch a scroller takes sooner shows none. It is the framework `RippleDrawable`'s wave, which
Compose Material 3 draws a press with: a soft circle from the touch, in the content's colour at the pressed
state's 10%, bounded by the pressed shape, spreading to rest in 450 ms while the finger is down, its centre
moving to the shape's middle, and fading out over 375 ms once the finger has lifted and those 450 ms are over.
No state layer shows beside it, as Compose shows none for a press; a hover's 8% does. The wave's sparkles are
not drawn. With animations removed, and on the agent's clock, a press is the wave at rest and a release takes
it away. The bars' targets ripple too, in the shape their state layer had (below), and so do the top layer's
menu rows and alert buttons.

**The launch window.** From Android 14 the launch theme names the platform's `system_surface_light` and
`system_surface_dark` (`res/values-v34`, `values-night-v34`), the colour the first frame's unsaid background
has, with the bars' icons set for it. On Android 12 and 13 the platform has no `surface` to name in a theme,
and the launch window is the device theme's own day or night background (`?android:attr/colorBackground`). An
app whose manifest names a launch colour launches on it instead in each scheme it names one for
(`background_color` in both, `color_scheme_light` or `color_scheme_dark` in one, LLP 1163 D2), as its iOS
launch screen and its web page's first paint do, following the device's scheme: the build writes a theme over
`ExactLaunch` for each scheme, with the colour behind the window and on Android 12's starting window and the
bars' icons dark over a light colour where the scheme names one (`agent-android.mjs` `androidLaunch`).

From Android 12 the starting window shows the launcher icon on that colour, as the platform has it; before 12
the window has no icon. `host.android.launchImage` replaces the icon with a picture, as iOS's launch screen
has one: from Android 12 it is the starting window's icon (`windowSplashScreenAnimatedIcon`), a layer list
with the picture at 108/192 of its `width`, because the platform lays the drawable out as an adaptive icon's
108 dp layer and shows that layer 192 dp wide, cut to a circle that wide on stock Android (measured on Android
16 and 17 emulators and an Android 14 phone, whose HyperOS does not cut it; the documented "288 dp within a
192 dp circle" draws it at two thirds of its width). Before 12 the picture, at its `width`, is a layer of the
window's background. `false` makes the icon transparent. The starting window still goes when the first frame
is drawn (`ExactActivity` `Splash`): on a phone (Android 14) no frame of the colour alone came between the
picture and the first frame.

## Android 10 and 11

An app runs on Android 10 or 11 when its manifest says so: `host.android.minimumOS` `"10"` or `"11"` (absent,
`"12"`) is the shell's minSdk. The reader is built for Android 10 (its minSdk 29, the app's library at the
NDK's API 29). A call of a later release is behind a `Build.VERSION.SDK_INT` check (lint's `NewApi` finds none
unguarded), and a class that names a later release's types is a nested class an older release never loads
(`ExactActivity.Back`, `Splash`). What Android 10 and 11 do in its place is in `Legacy.kt` and
`LegacyGlyphs.kt`, and on the Rust side in `host/painted/src/canvas/legacy.rs`; a newer release never enters
them. Only an app below Android 12 keeps the Kotlin of it (`app/proguard-legacy.pro`); for any other, R8 folds
each `SDK_INT` check against the app's minSdk and leaves none. The Rust of it (12 KB) is in every app's
library: the host's Rust is the same for every app.

| | Android 12 and later | Android 10 and 11 |
|---|---|---|
| A glyph run | `Canvas.drawGlyphs` (API 31) | each glyph's outline, which the Rust reads with swash from the file the reader's `Font` maps (`LegacyGlyphs.glyph`, a JNI call once per face and glyph), kept as a `Path` in ems; a run's outlines are filled as one path with the run's paint. A colour glyph is its image: a bitmap strike's (Noto Color Emoji's) at its own size, a COLR version 0 glyph's at 128 pixels an em; the 128 most recently drawn are kept. A COLRv1 glyph is its plain outline |
| JPEG, GIF, WebP, HEIF and AVIF | `AImageDecoder` (API 30; AVIF from API 31), looked up at run time | Android 11 (API 30) uses `AImageDecoder` (HEIF included; AVIF requires API 31); Android 10 (API 29) uses `ImageDecoder` (API 28; HEIF included), asked for headers and for the same size and crop through `Legacy.decode` from the Rust's decode threads |
| Edge to edge, the bars' icons | `setDecorFitsSystemWindows`, `WindowInsetsController` (API 30) | `systemUiVisibility` flags and the cutout's short edges |
| Insets, the window's size | `WindowInsets.Type`, `currentWindowMetrics` (API 30) | the root's system window, stable, cutout and gesture insets; `Display.getRealSize` |
| The keyboard, accessibility's nodes and events, a node's value | API 30's | `InputMethodManager`; `obtain()`; the value in its description |
| Haptics `CONFIRM`, `REJECT` | API 30's | the nearest older constants, as AndroidX's compat falls back |
| The device's colours | dynamic colour (API 31) | Material 3's baseline scheme |
| A radial gradient with two circles | API 31's constructor | the end circle, the start circle's radius folded into the stops when they share a centre |
| Back | `OnBackInvokedCallback` (API 33) | `onBackPressed` (also on Android 12) |

Not there below Android 12: a backdrop's blur (`RenderEffect`; what is behind shows unfiltered, as a
hand-built Android 10 app has no blur either), the overscroll stretch and its distance (`EdgeEffect`'s, API
31; Android 10's glow is not drawn, so an end shows nothing), Bold Text (the setting is Android 12's) and the
starting window's quick exit. A glyph's outline is filled as a path, unhinted and at its exact position, where
`drawGlyphs` draws it from HWUI's glyph atlas.

Tried on 2026-10-17 on a Galaxy Note 9 (Android 10, Adreno 630) against a Pixel 5 (Android 14) showing the
same screen with `drawGlyphs` and `AImageDecoder`: Noto Serif's fi, fl, ffi and ffl ligatures, Arabic's joined
forms, Devanagari's conjuncts and reph, a synthesized oblique, and emoji with a skin tone, a flag and a family
sequence draw the glyphs `drawGlyphs` draws, and a JPEG, a WebP and two animated GIFs decode, whole and
cropped. With both fallbacks forced on the Pixel, the same screen's text differs from `drawGlyphs` only along
glyph edges (0.5 to 3 % of a line's pixels), the outlines carrying 1 to 4 % more ink by coverage; its emoji
are not drawn, since Android 13 and later ship Noto Color Emoji as COLRv1 (Android 10 and 11 ship its CBDT
build).

What it costs, in Caltrain's release APK against the same tree without this work (10,555,651 bytes): at the
default `minimumOS`, `classes.dex` +1,440 (`ExactActivity.Back` and `Splash`) and `libexactcanvas.so` +11,776
(5,070 compressed; `canvas/legacy.rs` and the run-time lookup of `AImageDecoder`). At `"10"`, `classes.dex` is
+17,604 (the checks, R8's outlines of the newer calls, `Legacy`, `LegacyGlyphs`) and `resources.arsc` +256
(+22,932 in all, 0.2 %), in the one APK every release installs; at run time a newer release pays the `SDK_INT`
checks alone.

Not tried: Android 11 (no device), and a TypeScript data module: the Android Hermes bundle is built at the
NDK's API 30 (LLP 1107 §4.1), and whether its archives link and load at API 29 is unknown.

## Android TV (LLP 1115.001.003)

The phone's APK also runs on an Android TV, and its manifest puts the app in the TV launcher with the app's
banner: a 16:9 `any` PNG of its manifest's `icons` (LLP 1163 D6), else a plain one
(`app/src/main/res/drawable/banner.xml`). Build it as for a phone, then install it on a TV emulator:

```sh
bun scripts/agent-android.mjs build caltrain --apk
adb -s <serial> install -r host/android/app/build/caltrain/outputs/apk/release/app-release.apk
adb -s <serial> shell am start -a android.intent.action.MAIN -c android.intent.category.LEANBACK_LAUNCHER \
  -n com.exact.caltrain/dev.exact.app.MainActivity
```

On a TV:

- **Device facts.** The reader tells the host that the device is a TV (`Device.tv`, from the UI mode's type),
  and the app reads `pointer: none` and `hover: none`, as on tvOS. The page is 1080 CSS pixels tall, as Apple
  TV's is 1080 points (`Device.scale`): a 1080p TV draws one pixel per CSS pixel, not Android's two per dp.
  Its safe area is 5% in from each edge, Android TV's overscan margin (`presenter/window.rs`, `tv_margin`). A
  TV image has no dynamic colour, so the colour roles are Material's baseline scheme (`Palette.read`).
- **D-pad.** The arrows reach `key` handlers as `ArrowUp`, `ArrowDown`, `ArrowLeft` and `ArrowRight`
  (`Keys.named`, `Native.namedKey`). Their default action moves the focus by Android's `FocusFinder` rules
  (`host/painted/src/presenter/remote.rs`).
- **Select.** DPAD_CENTER is heard as `Enter`. It presses the focus, toggles a checkbox or switch, and checks
  a radio.
- **Back.** Back keeps the phone's order. With no route to go back from, it presses the shown button with
  `aria-keyshortcuts="Escape"`, as tvOS's Menu does.

A drive with `--reader` restarts the app, and its `type … key ArrowDown` reaches the presenter, not Android's
input. To test the real keys, send them with `adb shell input keyevent KEYCODE_DPAD_DOWN` while the drive
waits on real time (`"clock +15000 real"`). `focusGuide`, the media keys and text entry with the TV's keyboard
are not built.

## Still the benchmark's

The cut was the smallest one. Left in the reader:

- its 57 launch extras, and the `mi_*` and `x_*` families: compare switches (`owner=0`, `async=0`, `retain=0`,
  …) and `scenario`, `freeze`, `start`, `kinds` and `live`, with the `BENCH_*` variables they set
  (`Native.start` takes `live`);
- `startPitchDp`, the tag view (`tag=1`) and the coverage counters (`cover=1`);
- the heuristics that follow one scroller, the feed (which rows are recorded on the main thread, which are
  made first, where a row's platform view exists): a second scroller that scrolls has none of them;
- comments that speak of the benchmark's apps and its measurements.

## Not done

- **Blending outside one SVG.** Put the ink and its backdrop inside the same `svg`: the shared CPU painter
  composites them before the Android stream records one picture. A blend cannot read a box or another surface
  outside that SVG. If its picture cannot be composited, the SVG draws unblended with a `style-undrawn` note.
  Canvas 2D's `globalCompositeOperation = "multiply"` also blends within its own surface. Animated island
  costs on an Android device remain unmeasured (`QUEUE.md`, "Android's island pictures").
- **Most of LLP 1115.001.** The controls have the desktop painter's shapes, and a sheet or a chooser is
  refused. What is built of it:
  - *The reader answers accessibility services* (D13): the section above, with what was and was not seen of
    TalkBack and what is short of it.
  - *A header is the top app bar and the root tablist the navigation bar* (D11): the section above, with what
    is not built of it.
  - *An alert and a menu are windows* (D10): the section above, with what is not built of it.
  - *A text field is a real `EditText`* (D8): the section above, with what is not built of it.
  - *The device's colours* (D4, colours only) and *the channel out* (D5): the two sections above. The type
    ramp is not reported yet.
  - *A finger scrolls* (D7.1 to D7.3): the section above, with what is not built of it.
  - *An authored swipe yields the system's edges* (D7.5): a swipe row's own gesture does not start from the
    sides the system's Back gesture starts from, by the system-gesture insets `Native.window` tells, in place
    of the fixed 20 points the other hosts yield. With a button for Back there is no such edge, and nothing is
    yielded.
  - *Edge to edge* (D3.3, D3.4, D3.6). The reader tells exact2 the window's size, the display's density and
    the system's raw insets (bars, cutout, keyboard, gestures; `Native.window`) and pads nothing. exact2 says
    where the page is, what colour is behind it and each bar's icon appearance (`Native.chrome`); the reader
    puts the view there and makes that colour the window's background. `status-bar-style="light-content"`
    requests light status bar icons, `"dark-content"` dark icons, and `"auto"` the scheme where the winning
    declaration sits (LLP 1105 D7). An invalid bound value counts as unset. The independent
    `navigation-bar-style` request uses the same rules. Without a request, each bar follows its projected
    element’s ink, then the page’s scheme. The sixth chrome word packs light navigation icons in bit 0 and
    light status bar icons in bit 1, without changing the JNI array's size. Both API 30's appearance flags and
    API 29's system UI flags apply the two independently.

Resolution follows iOS's rule: among declarations in the shown scope, a descendant beats its ancestor; between
branches, paint rank and then sibling order decide. Hidden routes, unselected tabs, `display: none`, computed
`visibility: hidden`, viewless inline text and projected dialogs/menus do not compete. A lifted route header
counts at its route's place. The selected `modal` or `fullscreen` page excludes declarations painted behind
it; declarations painted above it still compete. A `display: none` navigation subtree or one inside a
dialog/menu projection cannot capture the bar. Without a covering page, the shown route and the root's own
nodes compete. `layout.statusBar` reports the resolved style (`light-content`, `dark-content` or `default`)
and source node, as a request, not an observation of the system's icons, through both Android agent carriers.

Differences from iOS: a `fullscreen` route covers the bar while selected; a `modal` one is a sheet below it,
so the bar stays the page's, though the sheet's own declarations still compete with the page's. A sibling
overlay painted above an Android modal can win; iOS excludes surrounding root nodes from its presented
navigation view's scope. There is no native sheet detent, compact-width trait or zoom presentation to consult:
iOS leaves the bar to the screen behind a medium sheet or an iPad sheet. There is also no native
navigation/presentation transition completion to wait for, so the request changes with committed state.
`status-bar-animation` is not applied on Android.

`system-bars-hidden` resolves by the same walk, apart from the style: `false` is a declaration, so a
descendant's `false` shows the bars its ancestor hides, and a covering page that declares nothing shows them.
Bit 2 of the sixth chrome word carries it. `ExactActivity` hides the status and navigation bars with
`WindowInsetsController.hide(systemBars())` and `BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE`, as a hand-built
immersive screen does (API 29: `Legacy`'s sticky immersive flags), and shows them again when no declaration
hides them; it acts on a change only, so a chrome that moves the page does not hide bars a swipe has just
shown. The insets are the system's: hidden bars report none, so the safe area keeps only the display cutout's
and the page grows into the space the bars left (API 29's stable insets keep the bars'). `layout.statusBar`
reports `hidden` and `hiddenSource` beside the style.

The software keyboard ends the page at its top, and the field being edited stays in view (once the page has
been painted in the viewport the keyboard left: the boxes a reveal goes by are the last paint's). The
keyboard's own slide is not followed frame by frame (`WindowInsetsAnimation`).
  - *The device's settings* (D3.1, `Device.kt`, `Native.configure`): night mode, the font scale (the root font
    size is 16 times it and scales ≥ 1.3 set `accessibilityTextSize`; Material's type ramp is a later stage),
    the locale, "remove animations", bold text (Android 12's font weight adjustment, weighting the system
    font), high contrast, whether the screen is a finger's or the device is a television, the touch slop,
    touch exploration as a screen reader proxy, the display orientation, and whether an enabled physical
    touchpad or external mouse is connected (which `PointerWatch` also updates live through
    `Native.finePointer` outside drives and televisions). The 12 or 24-hour clock shapes date formatting and
    `exactTime().formatLocale`'s hour cycle: where it differs from the locale's own, the locale carries
    `-u-hc-h12` or `-u-hc-h23`, as Apple tells it. The layout direction crosses too and changes nothing yet:
    exact2 has no door for it.
  - *Back, in order* (D6, `Native.back`): the keyboard closes first. A hosted handler and Exact’s dismissible
    layers take Back in their dispatcher’s registration order (see “Compose module views”). The selected route
    presses its named Back control, calls the root’s `navigate`, or uses the runner’s `back`. On Android TV, a
    visible `aria-keyshortcuts="Escape"` control takes unclaimed Back next. If nothing takes it at the root of
    another `routes` tab, Back returns to the first declared tab with its retained stack through the root’s
    `navigate` or the runner’s `select`. With nowhere to go, the system leaves the app with its animation.
    Android 14 and later preview a popped route or closing sheet as the gesture goes; cross-tab returns switch
    on release ([Sheets and route motion](#sheets-and-route-motion-llp-1115001-d10-d12)).
  - *A finger is a finger* (D7.4, D7.6). Each touch says what touched (`Native.touch`'s tool type), so a
    finger is a `touch` pointer to the app, hovers nothing, and shows no focus on what it presses. A key shows
    the focus again, but typing at a text field on the soft keyboard does not. The focus looks as Compose's,
    never as a ring: what presses shows its state layer (its content's colour at 10% over its shape, a
    checkbox's circle round its mark), a text field its indicator or, bare, its caret alone, and an inline
    link nothing. The system's touch slop, told with the settings, is how far a touch moves before it is a
    drag. A GPU canvas that holds the touch (its first finger landed on the canvas) takes every other finger
    that lands on it (`Native.finger`, `Fingers.kt`, `surfaces/fingers.rs`): each is a pointer of its own
    there, numbered from 2 and never reused, as on iOS, and stays the canvas's after the first finger lifts; a
    finger landing anywhere else is nobody's. A cancelled touch, one a scroll took among them, cancels each
    finger the canvas took. Unlike iOS, a finger on another canvas or on a control over the canvas is not that
    one's. Any other touch is one pointer still: a second finger cancels it, unless it is a scroll, which the
    second finger then takes. On a transform (`transformDragFor`), exact2 alone decides whether the second
    finger pairs with the first and what the pair becomes (`contact/pinch.rs`): its pinch or, past the slop
    together along an axis a scroller takes, that scroller's drag. The reader holds the touch's events from
    the second finger on, its end included, until exact2's word comes (`Native.paired`, read after each sample
    the reader sends meanwhile, on the owner thread's queue), then takes them as if it had come at once: a
    scroll begins at the sample after which the word came, with the way the pair's midpoint went, and follows
    that midpoint. exact2 tells every way a pair ends, by the touch's end at the latest; where it let go of
    the touch, what it claimed is no one's and the first finger decides alone. A touch that ended before its
    word came is taken when the word does, if the next touch is still waiting on its own answer.
  - *The lifecycle's first two parts* (D15): the manifest declares the configuration changes the host takes in
    place, an activity made again adopts the host that runs (`Native.start` on a thread that has one), and the
    host does no frame work while the activity is stopped. Android discards a stopped window's display lists,
    the reader's kept rows among them, so a start after a stop makes the reader again (`ExactActivity.read`)
    and the host paints everything for it; hosted views are made again with it. Nothing is saved for a process
    the system kills (D15.3).
- **Only the async lane's second tier builds it** (LLP 1133.002 stage 4): Weatherlight's APK, hourly, which
  compiles `exact-painted` for the Android target and the reader's Kotlin with a module's. Gradle is in none
  of the six checks.
- **The shell is a development build**: signed with the debug key. Its one activity turns keys on for every
  app, and gives none an app's own native module (LLP 1024) or a video player, which the benchmark's apps
  passed from an activity of their own. A package's implementation of a module is the exception (below,
  "Module implementations").
- **A GPU canvas over children**: a `Composite` surface (Caltrain's sky, `glass`, which refracts the content
  inside it) is given its children's picture (`gpu_texture`) and the page no longer paints them over it; built
  and unit tested on a Mac, not seen on a device.
- **An update store only at `"A"`, and no replaced Rust module.** `deploy.store.android` is `"0"` when absent,
  and the library then links no store. At `"A"` it links `exact-painted-update` (`canvas_jni!`'s `updates =`),
  whose store is under the reader's `noBackupFilesDir`, and takes signed plans, assets and TypeScript pairs
  (LLP 1030.006). An app's compatibility record is computed as its Linux crate's is, with platform `android`,
  and also records what the APK linked (`androidLinked`) and its Hermes bytecode version: a generation needing
  more is refused. Its `rustMode` is `off` in every trust (D1): the library links no Rust executor, so no
  generation's Rust pair is admitted.
- **The benchmark still builds its own copy** of the reader, which no longer matches this repository's JNI
  names.

## The Material reference

`reference/` is Compose Material 3 at the pinned version (`gradle/libs.versions.toml`), drawn on Robolectric's
native graphics, and the oracle that compares it with Exact's drawing of the same specimens (LLP
1115.001.001). It is in no app. On a machine with the SDK, Java 21 (`JAVA_HOME`) and Cargo:

bun host/android/reference/oracle.mjs            # draw both sides, compare, report bun
host/android/reference/oracle.mjs --compare  # compare what is already drawn bun
host/android/reference/tokens.mjs            # hold the schema's Material column to the pinned source bun
host/android/reference/tokens.mjs --diff 1.3.2   # what a version changed, for a bump

The report is `reference/build/oracle/report.html`. `specimens.json` lists the specimens, their probes and the
planted defects; each specimen's Exact half is `apps/material-specimens/specimens/<id>.contract`.

On a phone (D4's calibration, LLP 1115.001.001 §3), after the build box's run:

bun host/android/reference/oracle.mjs --phone <adb serial>

builds and installs the catalogue (`:reference`'s debug APK, which draws the specimen `--es id <id> --es
scheme light|dark|dynamic-light|dynamic-dark` names over the whole screen and logs `drawn` once settled) and
the specimen app (`agent-android.mjs build material-specimens --apk`), draws each specimen on the phone both
ways (the reader driven by `agent.mjs android --reader --plan`, which pushes the plan), and writes
`phone/floors.json`: each layer's largest difference between two renders of one side, and between the two
sides on the phone. It moves the phone's night mode and puts it back.
