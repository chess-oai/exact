# Android top layer, sheets, bars, and accessibility

Reference moved from [README.md](README.md): top-layer windows (alerts and menus), sheets and route motion,
Material bars, and accessibility.

## The top layer (LLP 1115.001 D10)

A confirmation and a menu are **windows of the platform's own**, not a layer painted in the page: an
alert-shaped `alertdialog` is a `Dialog` and a menu popover a `PopupWindow` (`Surfaces.kt`), the framework's
classes and no library. What is in each window is exact2's picture of Material 3's component. exact2's side is
`host/painted/src/presenter/top.rs` (what is open, what closes it), `top/shape.rs` (what an authored subtree
is) and `top/look.rs` (Material's metrics, measured and painted), with `canvas/surface.rs` for this host.

**Which host has one.** A shell that makes windows says so (`Presenter::serve_windows`, which the Canvas host
does as it boots). With no such shell (desktop Linux, a headless run, the agent) nothing changes: a popover's
invoker and a dialog's button are refused by the words they always were, and `showModal` is an unknown
command.

**What is presented.** The shape rule is the Apple hosts' (`ConfirmationShape.swift`), read here from the
kernel's tree, so it is written twice; it belongs in shared Rust.

- *An alert*: an `alertdialog` (a `dialog`, or a popover) whose rows are text, actions (a `button` with a
  `press` that closes it) and one cancel (a closing `button` with no `press`), at most three buttons; text and
  the cancel alone are the one-button alert. Opened by `showModal(id)` or a button's `commandfor` with
  `command="show-modal"`. Material's basic dialog: `surfaceContainerHigh`, 28 dp corners, 24 dp padding, 280
  to 560 dp wide and 24 dp from the window's sides; the `aria-label` (else the first line) as its headline,
  the rest as supporting text; text buttons at the trailing edge, the cancel first and then the actions as
  written, on a second line where they do not fit one; a `destructive` action in the error role.
- *A menu*: a popover that is no confirmation whose rows are `button` items (with `hr` dividers,
  `role="group"` sections of buttons, and on `role="menu"` an optional leading plain `text` or
  `aria-labelledby` heading), either unpainted or carrying `role="menu"` / `role="listbox"`. Opened by a
  button's `popovertarget`, or by holding a node that names it with `contextPopover` (its `contextmenu` runs
  first). Material's menu: `surfaceContainer`, 4 dp corners, 3 dp of elevation (the window's own shadow), 112
  to 280 dp wide. Rows start at 48 dp and grow with the subtitle, in body-medium and on-surface-variant. A
  checked row keeps its symbol leading and shows its check trailing, or shows a leading check when it has no
  symbol. A destructive action uses the error role. An `hr` draws a divider. It hangs under its invoker from
  the invoker's start, ends at the invoker's end where that does not fit, and opens upward where there is no
  room below (Compose's `DropdownMenuPositionProvider`); an authored `position-area` and its fallbacks place
  it through the shared region solver (`area::origin`), and a context menu opens where the finger is.
- *An authored modal `dialog`* (a plain `dialog` without `role="alertdialog"`, or any `dialog` whose author
  painted its own `background-color` or `background-image`, of any rows, a field included) is presented in
  HTML's top layer (LLP 1035.001 D11): the subtree laid out by the kernel and painted in the page's own stream
  over a scrim, as on the Linux desktop and Windows (`alert.rs`, LLP 1115.004 D10.7). When a plain `dialog`
  writes no surface styles, it takes Material's modal dialog surface (`surfaceContainerHigh`, 28 dp corners,
  24 dp padding, `overflow: auto`), with authored styles winning over those defaults. The page under it is
  inert, Back is its close request, `closedby="any"` closes it on a tap outside its box, a field in it is the
  reader's `EditText` like any other (it rides above the keyboard), and the focus returns to its invoker when
  it closes.
- *A `hint` or `manual` popover* (including a computed `popover` word outside HTML's four keywords) is painted
  as an in-page overlay (`alert.rs`, LLP 1021 D2) rather than a `PopupWindow` or `Dialog`, except a `<select>`
  shown in either state while no other window is up, whose options open in the `PopupWindow`. One window is up
  at a time: a menu, a select list or an alert opened while a `manual` select's list is up hides that list,
  which stays open and comes back when the other closes. Hardware Escape (`Surfaces.ESCAPE`) and system Back
  dismiss a newer `hint` before an open shell menu or select list. A shell menu or select list's `PopupWindow`
  is focusable and touch-modal, a window above the activity canvas the hint is painted in: a hint that
  overlaps the popup is drawn behind it, and a touch outside the popup (including on a hint drawn beside it)
  reaches nothing of the page. It dismisses a menu or a select's own list. At the list of a `<select>` shown
  in the `manual` state it does nothing, so the page beside that list, which Linux and Windows leave live,
  takes no touch and its fields no text (`Fields.covered`) until an option is chosen or `hidePopover` closes
  it; Back goes to the page. Making the page beside it live (`PopupWindow.setTouchModal`, a popup that leaves
  the focus to the page) is left to an Android lane.
- *An `auto` popover whose author painted its surface* (its own `background-color` or `background-image`,
  without `role="menu"` or `role="listbox"`, or not shaped as an alert or menu) opens the same way in the
  page's top layer (`alert.rs`, LLP 1035.001 D11, #3179): laid out as written, with no scrim and a live page
  beneath; Back, Escape and a completed tap outside close it (starting a scroll or drag leaves it open, and a
  completed outside tap still reaches what is under it), and a block `anchor()` inset places it against the
  element that opened it (LLP 1021 D2). Opening one while a modal dialog or modal confirmation is open keeps
  that dialog open and stacks the popover in the page's top layer (a descendant of a painted modal dialog
  stays interactive, while a sibling outside it remains inert under HTML modal inertness); a `role="menu"` or
  `role="listbox"` popover's `toggle` handler runs first, so rows that handler mounts make it a native menu,
  which opens.
- Anything else (a chooser with no text, a sheet, an unpainted `auto` popover that is no menu) is refused in
  the journal, and nothing opens.

**How a window is painted: a second stream, in a second view.** A surface is no part of the page's stream.
exact2 measures and paints it through a recorder of its own, and the words go to the reader inside the
statement of the surface (request kind 7, above), where the window's view (`Pane`) replays them with a
`Player` of its own. The stream is whole each time: it defines every face it draws with, shares no row, group,
layer or picture with the page, and a reader made again needs nothing the last one was sent. The kernel does
not lay a surface out: its size is Material's, computed from the window exact2 was told (`Native.window`) and
the person's font scale, and exact2 tells the reader the size the window is to be.

**What crosses.** One request kind out, one call in, and one more action on a call there was.

| Call | Direction | What it says |
|---|---|---|
| request kind 7 (`Presenter::tell_surface`, `Surfaces.told`) | exact2 tells | The surface that is open, by its serial: opened, painted again (a row lit, another scheme or font scale), moved or sized again, or closed. One surface is open at a time |
| `Native.surface(serial, what, x, y, tool)` (`CanvasHost::surface`, `Presenter::surface_tool`) | reader tells, on exact2's thread | What happened in that surface's window: a touch (`what` 0 down, 1 up, 2 move, 3 cancel) at the window's own pixels, with Android's `MotionEvent` tool type on down and up; the system dismissed the window (8: Back, Escape, a tap outside a menu); the reader could not make it (9); a key (16 Enter, 17 Tab, 18 Shift+Tab, 19 to 22 the arrows, 23 Space, 24 Escape). What is said of a serial that is no longer open is dropped |
| `Native.touch` with action 4 | reader tells | The touch that is down has been held still for the system's long-press time (`ViewConfiguration.getLongPressTimeout`), which the reader measures. A node with `draggable` nearer than any menu asks for its drag (request kind 23); else what names a context menu there opens it, and a move past the touch slop then lifts the node's drag (LLP 1094.000 D7, D8); the long-press haptic is asked for, and the touch presses nothing when it lifts |

exact2 does the hit testing: it knows each row's box in the surface, ripples the row a finger holds (in the
row's state-layer shape, the surface told again at each instant while the wave moves, as a bar is), and
chooses the row the finger lifts in. A driver reads the open surface from the agent's `state.surface` (each
row's authored node and its box in the window) and `tap`s a row by that node; `tree` rows are not marked.

**What a window gives, and what closes it.** Seen on a Pixel 10 Pro XL (Android 16):

- The alert is its own edge-to-edge non-floating dialog window (`ExactAlertDialog`) above the activity's,
  painting Material's 32% scrim in a fullscreen backdrop view instead of `FLAG_DIM_BEHIND` so Android's
  `DisplayPolicy` keeps the page's status and navigation bar appearance over the scrim. The menu is
  `ty=APPLICATION_PANEL`, `fl=WATCH_OUTSIDE_TOUCH`. Each takes the window focus.
- Back and Escape go to the window by the system's own routing, and the reader says it was dismissed. A tap
  outside dismisses a menu and does nothing to an alert; a tap on a page button under either presses nothing.
  An alert's cancel, Back and Escape close it and run nothing (unless its `closedby` is `none`); a row's tap
  closes the surface and then runs the row's `press`.
- While a surface is open the page is inert in exact2 as well: nothing of it is hit, keys go to the surface,
  and `Presenter::system_back` closes the surface before any route is asked, with the reader's back callback
  enabled (kind 5). The focus moves in: the page's node loses it (a hosted field's keyboard goes) and gets it
  back when the surface closes.
- **A hosted field cannot take the focus under a surface.** A hardware key ends touch mode, and the platform
  then focuses the activity window's first focusable view, a hosted `EditText`: before this was guarded, Tab
  in an alert put a caret in the field under the scrim and the keyboard rose when the alert closed. The
  fields' container blocks focus while a window is up (`Fields.covered`), and exact2 refuses such a focus
  (`Presenter::reader_field_focused`).
- Night mode changed with an alert or a menu open paints the same window again; a font scale changed with an
  alert open does too, larger where the text is. The app sent to the background and brought back keeps the
  same window, an alert's or a menu's, and the page is live once it closes. An activity made again is told the
  open surface anew and makes a new window for it.

A surface the reader cannot make (no window to attach to, a kind it does not know) is answered with 9: exact2
closes it, says so in the journal, and the page is live again. exact2's half of that is held by a test; no
phone has refused one.

**Motion** respects the system's animation scale and "remove animations". The alert uses a fade-only window
animation (`res/anim/exact_alert_*`, `res/values/motion.xml`, 180 ms in / 140 ms out) so its fullscreen scrim
fades without scaling inward from the screen edges.

**The menu is given its motion**, since the platform gives none to a popup it did not place (Charlie's ruling
of 2026-10-12: the window keeps Exact's placement, and Android animates it). Checked on a Pixel 10 Pro XL
first:

| The same menu | `dumpsys window`, its window's attributes | Filmed at 120 frames a second |
|---|---|---|
| placed by `showAtLocation`, nothing set (as it was) | no `wanim` | whole in one frame, gone in one |
| dropped from an anchor view (`showAsDropDown`), nothing set | `wanim=0x1030304`, the platform's drop-down style | grows over about 150 ms, leaves in about 100 |
| placed by `showAtLocation` with a window animation of its own (as it is) | `wanim=0x7f020005`, this library's | grows over about 130 ms, fades out in about 70 |

So `PopupWindow`'s default animation is the drop-down's, chosen only for a popup shown from an anchor. The
menu's window gets one of four styles (`PopupWindow.setAnimationStyle`; `res/values/motion.xml`,
`res/anim/exact_menu_*`), by the corner it grows from, which exact2 says with the surface (the flags' bits 2
and 3: the corner at its anchor, as `look::place` put the menu): a scale from 80% at that corner over 120 ms
with a 30 ms fade in, and a 75 ms fade out at its size, as Compose's `DropdownMenu` moved it (those four
numbers from memory of its source, not read that day). The window manager runs it as it runs any window's, so
the system's animation scale and "remove animations" apply. In the film every frame of both has the menu's
rows painted: none shows the page through an empty window.

**What it costs** (one Pixel, one run of each). Nothing is made until a surface opens: one window root before
any, and cold start within its spread (median 90 ms before, 93 after, twenty launches each). A surface's first
frame is committed about 35 ms after the touch lifts (alert 30 to 41, menu 29 to 37, five each). A closed
window is garbage until the next collection and is then gone (one root again); resident memory after the first
use stays about 8 MB above what it was before any, which has not been attributed.

**A select's menu** is the top layer's menu (`presenter/top/select.rs`), for both default appearance and
`appearance="none"`, as Material's exposed dropdown menu and a `Spinner` open theirs: a `PopupWindow` hung
under the select and no narrower than it, a row for each option, the chosen one checked and scrolled into
view, a disabled one disabled. A tap on a row chooses it (`input`, then `change`); a tap outside, Back or
Escape dismisses it and chooses nothing; the select keeps the focus while it is open. A key that opens it from
a hardware keyboard (Space, Enter, an arrow) puts the window's focus at the chosen row; in the window the
arrows and Tab move it and Enter or Space chooses. TalkBack reads it as a `ListView` of `CheckedTextView`
options, counted, the chosen one selected. Not seen on a phone yet.

Not built of D10:

- **Accessibility.** `uiautomator dump` shows an open alert as a window of its own holding one focused
  `android.view.View` with no text, description or children: TalkBack lands on it and has nothing to read
  (D13).
- **A text field inside a surface's window.** The shape rule admits text and buttons only, so a dialog with an
  `input` is no alert and is refused, unless its author painted its surface (above).
- A bottom sheet for a chooser or a `dialog` its author lays out (a `modal` route is one:
  [Sheets](#sheets-and-route-motion-llp-1115001-d10-d12)), submenus as cascades (a row that opens another menu
  replaces the first), a menu or a dialog taller than the window (it is not scrolled), a raster image in a
  menu row.
- Material's own type scaling above 100% (sizes are sp taken linearly), and the device's own face.
- An outside tap that dismisses an alert whose author wrote `closedby="any"`: lowering implies `any` for every
  `alertdialog` today, so the two cannot be told apart (LLP 1115.000 D13.4).
- Hardware keys on the page forward printable characters, Enter and Backspace (keydown only, at the focused
  node or first root), plus Tab (without Ctrl, Alt or Meta), the four arrows (without Ctrl, Alt or Meta off a
  TV) and a TV remote's Select (`Keys.named`, `Native.namedKey`, `key`, `keycapture` and `keyup`); moving
  focus between unrelated controls by arrow off a TV, and other navigation or function keys such as Home, End,
  PageUp, PageDown, Delete and Escape, are not built for the page (arrows, Tab, Enter, Space and Escape reach
  a top-layer surface).

Not checked on a phone in this menu/dialog qualification: Shelf itself (its Android crate is
`apps/shelf/android`; the fixture uses its shapes); an `alertdialog` written as a popover (also absent from
the tests); a font scale changed with a menu open; rotation with a surface open; a second display; TalkBack.
The dialog's width between its limits is the window less 24 dp a side, which was not compared with a Compose
dialog on the same phone, and no screenshot here was compared with a reference app's.

## Sheets and route motion (LLP 1115.001 D10, D12)

The presenter places these routes itself (`host/painted/src/presenter/stage.rs`, drawn by `paint/stage.rs`),
on a shell that shows bars; desktop Linux and the headless carrier show a `modal` route as written, with no
motion.

**A `modal` route is Material 3's modal bottom sheet** (Compose's `ModalBottomSheet` and
`BottomSheetDefaults`): as wide as the window up to 640 dp and centred, its top corners 28 dp,
`surfaceContainerLow` under a route that writes no `background-color`, a 32 by 4 dp drag handle 22 dp below
its top (`onSurfaceVariant` at 40 %), over a scrim of 32 % black that covers the window: the page's bars, the
status bar, and what the app wrote after its routes, such as a tab bar of its own. It is drawn in the page's
surface, not a window of its own (LLP 1115.001 D10, amended): the page's own walk paints it, so its fields,
its touches and TalkBack are the page's, and the bars of the page beneath are drawn in the page under the
scrim while it is up (the reader is told none). Its heights are `navigationDetent`'s, shortest first: `large`
(the default) the window below the status bar, `medium` half that, a point height or a percentage of the
tallest, `fit-content` the route laid out on its own with its height left to its content (the handle's room
included, as the iOS host measures it), each with the gesture bar's room added below and none taller than the
tallest. It opens at `navigationInitialDetent`, else the first. While the keyboard is up it rests at its
tallest, but for a sheet resting at `fit-content`: that keeps its content's height and sits on the keys, as
Compose's `ModalBottomSheet` rises with the IME inset, and goes to the tallest only where its content and the
keyboard do not fit under the status bar. Its route is laid out at its tallest, as Compose lays out a sheet's
content, inset by the handle's 48 dp at its top and the gesture bar at its foot: at a lower detent the rest is
below the window's edge. A `modal` route with no header bar therefore starts below the status bar
(expo/exact#234).

It slides up as it opens (350 ms, emphasized decelerate) and down as it leaves (200 ms, emphasized accelerate)
from where it was, its last drawing kept for that (`paint/tape.rs`), so a sheet the app closes slides out too.
A drag on its handle, a header or a form's rows moves it once past the system's 8 dp slop, letting go of what
the finger pressed. Dragging up on a vertical list raises a sheet with several detents. Once the sheet reaches
its tallest detent, the rest of the same movement scrolls the list. Dragging down scrolls the list and its
parents to their start before lowering the sheet. A list that hears `refresh` keeps its downward pull, even
when short or empty. A single-detent sheet leaves scrolling to its list. A horizontal drag retires the pending
sheet drag. Let go and the sheet rests on the detent its speed carries it to, or leaves the window. A drag
that began on a module view that disallowed interception is the view's ("Pickers and hatches" above). A tap on
the scrim dismisses it. Either dismissal closes the sheet whole, with any route pushed inside it: a root that
hears `navigate` is sent to the location beneath the sheet, else Back goes once for each route it holds.
`closedby="none"` keeps it: the scrim takes the tap and the sheet does not go below its lowest detent. System
Back is the route's own (D6), so Back from a route pushed inside a sheet goes to the route before it in the
sheet. While it is up the page beneath is inert, the navigation bar too, and TalkBack's pane is the sheet,
titled by its first heading.

**A route pushed while a sheet is on top is shown in it** (expo/exact#326): laid out at the sheet's width and
height, the sheet keeping the detents of the route that opened it, the page beneath still under the scrim. A
`fullscreen` route ends the sheet's stack: a route pushed over it is a page. A `fullscreen` route presented
over a sheet covers it: the sheet takes no touch and is not TalkBack's pane, the bars are the shell's again,
and the sheet shows beneath the route only where that route's author wrote a background.

**A push and a pop cross on Material's shared X axis**, in the page or inside a sheet: the route that leaves
moves 30 dp toward where it goes and fades over the first 35 % of 300 ms, the one that arrives moves in 30 dp
from the other side and fades in over the rest (`FastOutSlowIn`). The top app bar crosses with its route: the
bars are drawn in the page for the crossing. A popped route is drawn from its kept drawing. In a seekable
drive, `clock settle` ends sheet and route transitions. To see them play in an `android --live` drive, record
it with `adb shell screenrecord`.

**A pushed or full-screen route with `navigationSource`** uses Material's container transform when the named
source is visible in the route beneath. It picks the first matching `id` by node id, as the iOS zoom does, and
uses the source's last painted rectangle, including scrolling and transforms. The route's whole box grows from
that rectangle, fitted by width and clipped to the moving container's height, with corners rounding to 16 dp
at the source and content fading in over the first 30 %. The route beneath stays at rest. Back shrinks the
kept drawing into the source, fading out over the last 30 %; it rechecks the source's current geometry and
visibility, including rounded overflow clips. A missing, hidden, fully clipped or offscreen source uses the
shared axis for a pushed route and a cut for a full-screen route, on both entrance and return. Reader-owned
transform or opacity tracks on the source or an ancestor also take this fallback, since the stage cannot read
their live samples. A full-screen entrance without a usable source offers no predictive Back preview. The
source binding follows the live route, including changes and clearing it, and survives switching tabs until
the route leaves its stack. A predictive Back's committed return starts at the preview's pose. Inside a sheet
the shared axis stays; Remove animations cuts. This transforms the whole route rather than aligning to a
matching image inside it as UIKit can.

The timing follows Material's `MaterialContainerTransform`: `motionDurationMedium4` (400 ms) entering,
`motionDurationMedium3` (350 ms) returning, and `motionEasingEmphasizedInterpolator` (the two-segment
[Material 3 emphasized
path](https://github.com/material-components/material-components-android/blob/master/lib/java/com/google/android/material/motion/res/values/tokens.xml)).

**A switch to another stack** (a tab selected by the navigation bar or an app's own `select`, or a root
replaced) uses Material's **fade through** over 300 ms. As in
[`MaterialFadeThrough`](https://github.com/material-components/material-components-android/blob/master/lib/java/com/google/android/material/transition/MaterialFadeThrough.java),
M3's emphasized easing drives both the fade and scale: the leaving route fades out over the first 35 % of
eased progress, the arriving route fades in over the rest, and its scale grows from 92 % to 100 % about the
window's centre over the whole transition. Each route's top app bar fades at its resting size and window
position. In a tabbed root the whole tabpanel crosses, not only its route. The top page's drawing, including a
`fullscreen` page, is kept before a switch can remove it, and released when the crossing ends. A switch with a
sheet open, inside a sheet, or under reduced motion cuts. Pushes and pops inside a tab keep the shared axis.

Both crossings are drawn where the page draws the routes, so each route keeps its ancestors' transform,
opacity and clip, its place in the stacking order, and is hit only where it shows. A route that a commit
removed is drawn from its kept drawing relative to its nearest surviving ancestor, under that ancestor's
current transform, scroll and compositing. The complete removed branch keeps its backgrounds, borders, shadows
and compositing; its placement is applied once, including row-local and scroll offsets. Sticky constraints
follow surviving scrollers' current offsets; a removed scroller stays as recorded. The drawing takes no touch.
The drawing is kept on every frame by walking the branch a second time. A retained list row goes into it with
its portable draw commands and a reference, its `RenderNode` kept until no drawing holds it. Those commands
are recorded on first attachment and reused until the row changes. A filter rasterizes the commands at replay,
including when an ancestor gains a filter during the fade. Scrolling an unchanged, unfiltered list walks none
of its rows twice, and a switch mid-scroll fades. Subtree paint bounds include the outgoing drawing at its
current placement, so a shrinking ancestor's filter, offscreen plane or retained row does not crop it.
Authored clips and masks still apply. A kept drawing scaled or turned (Back's preview, an authored exit, an
ancestor's transform) draws such a row with op 55, which places its `RenderNode` by a matrix where op 17
places it by a translation.

**Predictive Back** (Android 14, `OnBackAnimationCallback`, `Native.backProgress`): the reader passes the
gesture's start, progress and edge, and its cancel. Where Back would pop a route, the route shrinks toward 90
%, moves toward the side the swipe came from by a twentieth of the width less 8 dp and rounds its corners to
28 dp, the route it returns to drawn beneath; where Back would close a sheet, the sheet shrinks toward 90 %
about its foot. Only what Back's order would take is previewed: nothing while a menu or a surface of the top
layer is open, nor where the route's Back control is disabled. A cancel puts it back over 150 ms, and so does
a commit whose Back handler keeps the route. Otherwise the commit is Back itself, in its order, and the pop
goes on from where the preview left the route. Nothing commits before the gesture does. On Android 13 Back is
heard only when it is done.

With "remove animations" nothing moves: a sheet is at rest at once, a push is a cut, and there is no preview.

Seen on an Android 16 emulator (API 36.1, 2.625 pixels a dp) with an app made for it: a sheet at `medium` and
`large`, dragged up by its handle and flung out, a headerless `modal` route below the status bar, a route
pushed inside a sheet and popped with Back, the keyboard raising a sheet, and a push and a pop crossing,
filmed on the agent's clock. The callback registers as an animation callback (`CoreBackPreview`), but a swipe
`adb` injects is not the system's Back gesture, so the preview itself was seen only in the presenter's tests.

Not built: continuous hand-off between a sheet and a scroller in it. Ownership stays fixed for each contact:
after raising the sheet to its tallest detent, lift and swipe again to scroll the list. Also not built: a
`fullscreen` route's entrance without a visible `navigationSource`; a sheet's window of its own (the IME's
insets move it by ending the page, as they move any page).

## The bars (LLP 1115.001 D11)

A route's `header` is Material 3's **top app bar** and the navigation root's `tablist` is its **navigation
bar** (`Bars.kt`). Each is a picture exact2 paints, replayed in a `Pane` of its own over the page, as a
surface of the top layer is replayed in a window of its own: no library, and none of the framework's widgets.
exact2's side is `kernel/src/bars.rs` (what counts as either), `host/painted/src/bars.rs` (what leaves the
page for them), `presenter/bars.rs` (what each says, where it is, what a touch does) and
`presenter/bars/look.rs` (Material's metrics, measured and painted), with `canvas/surface.rs` for this host.

**One rule, two hosts.** What is header-shaped, and which tablist is the root's, is decided in the kernel
(`exact_kernel::bars`), not here: a route whose first child is a `header` holding exactly one heading; the
heading its title; its buttons before the heading leading and after it trailing; the stack's Back control the
platform's own Back on a pushed route. iOS makes UIKit's navigation bar from the same rule
(`HeaderRule.swift`). What each bar becomes is the platform's: nothing below is UIKit's.

**Which host has them.** A shell that shows bars says so (`Presenter::serve_bars`, which the Canvas host does
as it boots, beside `serve_windows`). With no such shell (desktop Linux, a headless run, the headless Android
carrier) nothing is projected: the header and the tablist are laid out and painted in the page as written.

**Out of the page, as iOS takes them.** After each commit the host reads the first navigation root's routes
and tabs by the rule and tells the kernel what the bars cover (`HostCover`, the Apple hosts' own):

- the header a top bar replaces takes no room and is neither painted nor hit;
- the tablist the navigation bar replaces, likewise;
- under default `viewport-fit="auto"` with a primary navigation root, the document covers the whole window
  while `env(safe-area-inset-*)` stays `0` and the window safe area is exposed via
  `var(--exact-safe-area-inset-*)` (LLP 1123 D1). Each route clears the top bar (`status + max(64, 28 *
  font_scale)` dp, or `status + max(64, 44 * font_scale)` dp with a subtitle), the navigation bar (`gesture +
  80` dp), and any system bars or cutouts it reaches, so `-exact-safe-area` can opt individual edges out to
  run behind them as on iOS.

So a barred route's content starts under the top bar and ends at the navigation bar, and neither bar is in the
page's stream. Both are over it: the top bar at the window's top, reaching under the status bar, whose area is
the bar's own colour; the navigation bar at the window's bottom, reaching under the gesture bar. **A keyboard
does not move the navigation bar.** It ends the page above itself and covers the bar, as it covers a Material
app's, and the room the bar took of the routes goes to nothing while it is covered (`Presenter::fit_bars`).

The title, Up arrow, action icons and unselected destinations use the bar element’s own `color`, or black or
white on its authored background. A subtitle uses its own `color`, else the header’s own `color`, else the
ground scheme’s `onSurfaceVariant` when it reads at [4.5:1](https://www.w3.org/TR/WCAG22/#contrast-minimum)
with matching polarity on the bar’s background (falling back to black or white on midtones and saturated
fills). A heading’s or enabled button’s own `color` still wins. On an authored bar background, accent ink
below [4.5:1 for text](https://www.w3.org/TR/WCAG22/#contrast-minimum) or [3:1 for
symbols](https://www.w3.org/TR/WCAG22/#non-text-contrast) takes the other scheme’s role, then another readable
tone of the same hue if needed. On translucent fills, automatic ink uses the window colour behind the band (or
the sheet’s surface behind a sheet bar). Set `color` when page content shows through. The ink roles below are
defaults.

**The top app bar** (Compose’s small `TopAppBar`)

| | Here | Material 3 |
|---|---|---|
| Height | `max(64, 28 * font_scale)` dp under the status bar, or `max(64, 44 * font_scale)` dp with a subtitle | 64 dp (`AppBarSmallTokens.ContainerHeight`), growing with title content (`TopAppBarMeasurePolicy`) |
| Colour | The header’s `background-color`, through the status bar. By default, `surface` at rest and `surfaceContainer` on scroll | the same two (`OnScrollContainerColor`) |
| Title | the heading, title-large (22/28 sp, regular), `onSurface`, one line cut with an ellipsis; 16 dp from the side, or 4 dp after what leads it (56 dp after the Up arrow) | the same (`TopAppBarLayout`: the title's box at `TopAppBarTitleInset` or after the navigation icon, its own 4 dp padding) |
| Subtitle | the first shown, visible, non-blank plain `text` after the heading inside its title group (`Kernel::header_subtitle`), label-medium (12/16 sp, medium, 0.5 tracking), its own `color`, else the header's own `color`, else `onSurfaceVariant` (falling back to black or white below 4.5:1 on an authored background), one line cut with an ellipsis, stacked 0 dp beneath the title on the same start edge and vertically centred together | `AppBarSmallTokens.SubtitleFont` (`LabelMedium`), `AppBarTokens.SubtitleColor` (`OnSurfaceVariant`), 0 dp gap in `SingleRowTopAppBar` |
| Up arrow | on a pushed route: Material Symbols' `arrow_back`, 24 dp in a 48 dp target 4 dp from the side, `onSurface` | the same |
| Buttons | the header's, leading before the heading and trailing after it, 4 dp from the side: a 24 dp symbol in a 48 dp target (`onSurfaceVariant`) for a symbol button; a constrained badge face (a single filled box child holding a picture, initial text or symbol, matching Apple's `BadgeFace`) at 36 dp inside a 48 dp target with authored fill, corners, `object-fit` and fallback; else a text button (label-large, `primary`, 12 dp padding, at least 58 dp wide) | icon buttons, avatar buttons and text buttons, the same metrics |
| Held | the ripple (above), in a 40 dp circle on an icon, a pill on a text button | the ripple, bounded by the icon button's 40 dp circle |

A level-1 heading is the same small bar: Material's medium and large bars, which collapse as the content
scrolls, are S3's, and so is the change of colour as a transition (it switches in one frame here; Compose
animates it). The Up arrow goes Back in Back's own order (D6, `Presenter::system_back`), so it presses the
route's authored Back control where there is one, which is then no item of the bar. A full-screen route
(`navigationPresentation="fullscreen"`) has no Up arrow, and its Back control is the bar's leading item, where
Material's full-screen dialog has a close icon. A header-shaped `modal` sheet projects the same 64 dp small
bar (growing with `font_scale`) beneath its drag handle and ignores `header` `height` and `min-height` (LLP
1115.001 D11, LLP 1156.008.001 B5). A pushed route with no header of the bar's has no bar at all: Android's
Back is the system's, not a bar's button. A route with `navigationBar="none"`, or a header with
`appearance="none"`, keeps its header in flow for custom bar heights or chrome.

**Search in a header** stays in the page, under the bar: a header that holds an `input type="search"` (or a
`tablist`) is not taken out whole. What the bar shows of it (the heading, the buttons, and whatever else holds
neither) is, and the field keeps its place in what is left of the header. Material's own answer is a search
bar that opens a search view, or a search action in the bar; neither is built.

**The navigation bar** (Compose's `NavigationBar`):

| | Here | Material 3 |
|---|---|---|
| Height | 80 dp, over the gesture bar | 80 dp |
| Colour | The root tablist’s `background-color`, through the gesture bar. Defaults to `surfaceContainer` | `surfaceContainer` |
| Destinations | the root tablist's tabs that name a panel, sharing the width 8 dp apart | 3 to 5, the same (`NavigationBarItemHorizontalPadding`) |
| Symbol and label | a 24 dp symbol 16 dp from the top, its label under it (label-medium, 12/16 sp), 16 dp from the bottom | the same |
| Active indicator | a 56 by 32 dp pill in `secondaryContainer` behind the selected symbol or lone label, seeded by the root accent when written, else by the design’s `AccentColor` | 56 by 32 dp in the theme’s `secondaryContainer` |
| Colours | the selected symbol uses `onSecondaryContainer` and its label uses `secondary` from the same seed. A lone label on a seeded indicator uses `onSecondaryContainer` when `secondary` falls below 4.5:1 against the pill. Unselected destinations use the tablist’s ink, defaulting to `onSurfaceVariant`, at 38 % when disabled | `NavigationBarItemDefaults.colors` reads the theme’s selected and unselected roles |
| Badge | a tab's badge box (LLP 1075.003 §9.9): its text, label-small in `onError` on an `error` pill at least 16 dp square, 4 dp either side of the text, its start 12 dp before the symbol's end and 14 dp into it; not run on a device | `Badge` with content in a `BadgedBox` (`BadgeTokens`, `Badge.kt`, read at the pinned version) |

"Here" in both tables is what was seen on a Pixel 10 Pro XL (Android 16, 2.4375 pixels a dp), from
`state.bars` and its screenshots: the top bar's view is 317 pixels tall (a 66.05 dp status bar and 64 dp), the
navigation bar's 254 (80 dp and a 24.2 dp gesture bar); read off the pictures, the indicator is about 156 by
77 pixels and the title's first glyph about 40 pixels from the side, about 129 after the arrow. "Material 3"
is the Compose Material 3 library's `TopAppBar` and `NavigationBar` and their tokens (`TopAppBarSmallTokens`,
`NavigationBarTokens`) as remembered, not read against the library that day. Both bars' are now read from it
at the pinned version: their numbers are the schema's `top-` and `nav-` rows (`reference/rows.json`), and the
Material oracle compares each with Compose's.

A destination tapped again while it is selected and its stack is at its root scrolls that route's content to
its top, as iOS does (in one step: nothing animates it). Above its root the tap is the app's own. At the
largest font scale (2.0) the label is twice as tall and the 80 dp still hold it; past that the bar would grow,
as Compose's does. The bar shows on every route but a sheet's, which comes up over it and dims it with the
page.

**What crosses.** One statement out, one call in.

| Call | Direction | What it says |
|---|---|---|
| `Native.bars()` (`CanvasHost::bars`, `Presenter::reader_bars`) | exact2 tells, with each stream | Null while nothing changed. Else a count, then for each bar: which it is (1 the top app bar, 2 the navigation bar), its frame in the window (x, y, width, height, pixels), a count of words and that many: its picture, an op stream of its own, whole (it defines every face and picture it draws with). A bar a statement leaves out is gone |
| `Native.bar(which, what, x, y, tool)` (`CanvasHost::bar`, `Presenter::bar_tool`) | reader tells, on exact2's thread | A touch in that bar (`what` 0 down, 1 up, 2 move, 3 cancel) at the bar's own pixels, with Android's `MotionEvent` tool type on down and up and the remaining active-tool bitmask (1 touch, 2 pen, 4 mouse; 0 unset) on intermediate moves and pointer changes. exact2 does the hit testing: it lights the target a finger holds and chooses the one the finger lifts in |

The statement is taken with each stream (`Owner.Pub.bars`) and not on the channel, so a bar and the page under
it change in one frame. The reader's two views are made with the reader and laid out by hand when a statement
says where they are: a statement often arrives while the page's view is being drawn, where a layout asked of
the parent would come a frame late. They sit in a layer of their own over the page (the window's size, drawing
nothing itself and taking no touch), which the frame's drawing reaches after the page's view and records again
in that same pass. On a tab switch, the bar statement arrives on the frame the crossing starts. The page and
title then fade through over 300 ms; the navigation bar's indicator updates on that first frame. A cold launch
was not read frame by frame: it is under the launcher's own opening animation.

**Addressing what is in a bar.** A driver reads the bars from the agent's `state.bars`: each one's frame in
the window, what it says, and each target's authored node and box (`kind` is `up`, `item` or `tab`). `tap`
names a node as it always did: a header's button or a tab is chosen in its bar (the answer says `"bar":"top"`
or `"bottom"`), and on a pushed route the authored Back control is the Up arrow. `tree` still shows the
authored header and tablist, which the page no longer paints. To an accessibility service each bar is one
`android.view.View` with its own bounds and no text, description or children (`uiautomator dump`:
`[0,0][1080,317]` and `[0,2150][1080,2404]` on a Pixel 10 Pro XL), as a surface's window is: TalkBack has
nothing to read in either until D13's provider serves them.

**What it costs** (one Pixel 10 Pro XL, twenty cold starts each, `am start -W` after a force-stop, the two
builds in alternating blocks of ten, each build installed fresh). Against the same main built without the bars
(`db7a98a02`): Shelf's median 89.5 ms before and 89.5 after (quartiles 88 to 93 and 87 to 94); Caltrain's,
which has no bars, 90.0 and 90.0. A session an hour earlier against the older base gave Shelf 94.5 and 95.5
and Caltrain 90.5 and 95.5: sessions differ by more than the bars do. The first frame now carries two more
pictures and the page is laid out once more as it boots; neither shows. Shelf's APK is 70,644 bytes larger
(20,506,607 to 20,577,251), Caltrain's 10,420.

**Direction.** A projected header and tablist follow their own computed `direction`: the Up arrow, title,
buttons, destinations, badges and touch targets mirror together. Each heading, button and tab label keeps its
own computed direction for shaping and truncation. Alerts and menus use their presented element's direction
for placement; each action, option, section heading and alert text keeps its own direction. Adjacent alert
message texts with the same direction form one paragraph; a change of direction starts another. Accessibility
bounds cover the aligned text. Horizontal keys follow the mirrored alert buttons, while Tab keeps its existing
order. A switch's off thumb sits at inline start. Hosted text fields receive Android's `layoutDirection` and
`textDirection`; their resolved CSS alignment and field placement stay physical. The application manifest
enables RTL support; the activity root stays LTR so the reader's physical coordinates are not mirrored again,
and popup menus use explicit left/top gravity. These paths are covered by headless presenter and JVM tests; an
Android device run remains owed.

Not built of D11:

- **The medium and large top app bars**, which collapse as the content scrolls (S3); the colour change as a
  transition; a centred title; an overflow menu for buttons that do not fit (they are all placed, and the
  title is cut first).
- **Segmented-button qualification and motion.** Content and header `tablist`s, and `radiogroup`s, use
  Compose's `SingleChoiceSegmentedButtonRow` treatment (`kernel/src/segmented.rs`,
  `host/painted/src/paint/segment.rs`). A header's tablist stays in the page under the bar, as its search
  field does. Tabs keep their tab semantics and `aria-selected`; root navigation tabs keep the navigation bar,
  and `appearance="none"` keeps authored paint. Headless kernel and presenter tests cover the treatment. The
  Material oracle's `segmented-buttons` specimen matches Compose's height, corners, outline, colours and
  baselines, headless and on an API 36 emulator; a hugging group is 2 dp wider (QUEUE). The outline is whole
  pixels, as `Modifier.border` rounds it. A phone run remains owed, as does Compose's motion (the label slides
  and the check grows; here both change at once).
- **List items' slots and type.** A grouped list's rows take `ListItem`'s padding, leading gap and 56 dp
  minimum height. A statically visible title and subtitle stacked in a column take a 72 dp minimum.
  Conditional content grows from the 56 dp minimum. The page, list and cards share `ListItem`'s `surface`
  colour, and rows have no separator (`grouped-*` rows' Material cells). The leading and trailing slots' sizes
  and colours, the supporting text's style, the three-line item and Material's section headers remain open.
- **A header's rich title**: the avatar, glyph-line subtitles (symbols beside text) and the tap on the title
  that iOS shows are not read here (plain-text subtitles are projected above).
- **`onSecondaryContainer`** for the selected symbol, badges, a navigation rail on a wide window, and hiding
  the navigation bar for a route pushed while the tablist is hidden (the bar follows the tablist's own
  `display`).
- **A window whose page does not start at its top.** The top bar is at the window's top and its room is taken
  from each route's own top edge: a route that begins lower in the page (under a banner of the app's own)
  would have the bar over what is above it. A page under `viewport-fit="cover"` that pads itself by
  `env(safe-area-inset-*)` is inset by the bar as well as by its own padding.
- **The content scroller rule** (`navigationScroll`, else the first node under the route that scrolls up and
  down) is written a second time here, in `presenter/bars.rs`: it is the iOS host's `contentScroller`, in
  Swift.
- A bar's symbols are still the symbol table's paths (D14 is S2's), but for the Up arrow.

## Accessibility (LLP 1115.001 D13)

What the reader shows is painted: the page in one view, each bar and each surface of the top layer in a
`Pane`. None of it said anything to an accessibility service, so TalkBack read an Exact app as one unlabelled
view. The reader's root (`Root`, `Access.kt`) now answers through an `AccessibilityNodeProvider` whose virtual
nodes are exact2's own statement of the tree (`host/painted/src/presenter/access.rs`), which reads the
kernel's tree as the Apple hosts do.

**Why the root, and not the page's view.** The bars are over the page's view and reach outside it (the top app
bar fills the status bar's area), and the hosted text fields are its siblings, under it. The root holds all
three, fills the window, and is where a finger's hover arrives first. The page's view, the bars' layer and its
panes are marked not important for accessibility: they are pictures.

**What a node is**, in the order a person reads: the top app bar's nodes (the Up arrow, leading buttons, the
title, trailing buttons), then the page's, then the navigation bar's.

| exact2's node | Android's node | Said by |
|---|---|---|
| text | `android.widget.TextView` | its text |
| a heading | `TextView`, `isHeading` | the flag; Android has no heading level |
| a button; a row of a menu or an alert | `android.widget.Button` | its text; click, and long click where it names a context menu |
| a link (`href`, `role="link"`) | `TextView`, role description `link` | the role description |
| a checkbox, a switch, a radio | `CheckBox`, `Switch`, `RadioButton` | checkable and checked |
| a button with `aria-pressed` | `android.widget.ToggleButton` | checkable and checked |
| a range | `android.widget.SeekBar` | its range; scroll forward and backward step it, set progress sets it |
| progress | `android.widget.ProgressBar` | its range where it has one |
| a named image | `android.widget.ImageView` | its content description |
| a `select` | `android.widget.Spinner` | its name as content description, its choice as state description |
| a tab; a navigation bar's destination | `android.view.View`, role description `Tab` | selected, its place among the tabs; no click while selected, as Material's own |
| a `tablist`; the navigation bar | `android.view.ViewGroup` | a collection of one row, single selection |
| a scroll container that scrolls | `ScrollView`, `HorizontalScrollView` | scrollable; scroll forward and backward; a list's rows give it a collection |
| the Up arrow | `android.widget.ImageButton` | the framework's own words for it (`action_bar_up_description`: "Navigate up"), in the device's language |
| a hosted text field | none: the field's own `EditText` | below |

Hidden, inert and `aria-hidden` subtrees, and what a scroller does not show, are no nodes. A node's
description (`aria-description`, `aria-describedby`) is its tooltip text. A node's `testId` is its
`AccessibilityNodeInfo.viewIdResourceName` when the service requests view IDs (`FLAG_REPORT_VIEW_IDS`),
formatted as `<package>:id/<testId>` to match a native view with `android:id`. A live region (`aria-live`,
`role="status"`, `role="alert"`) is a node with Android's live-region mode.

**Identity.** A node's virtual id is exact2's identity for it: the view's own id, which the runner keeps while
the view lives; under a list's row, a hash of the list's identity, the row's item key and the node's place in
the row, since a row's views may be given to another item. So it is the same node after a commit, a scroll,
and a row that leaves and returns (`presenter/access_tests.rs`). The Up arrow, an alert's headline and its
text, and a page that scrolls as a whole have fixed ids of their own.

**What reports itself is not reported twice.**

- *A hosted text field* is a real `EditText` (`Fields.kt`). Where exact2's tree has one, the provider adds the
  field's own view as the child, in its place in the order, and the field's node says it stands under that
  parent and takes its accessible name as its hint (`Access.Stand`). Android's own node for it says the rest:
  its text, that it is an edit box, its selection, its actions.
- *An alert and a menu are windows.* While one is open exact2's tree is that surface alone, in the window's
  own pixels: its pane answers with it, and the root answers with no node. The alert's window is titled by its
  headline, as the platform's own alert is. Android itself leaves the activity's window out of what a service
  is given while either is up (seen with `uiautomator dump --windows`), so the page is unreachable twice over.
- *Hosted elements* (a web view, a video) report themselves; their layer is added after exact2's nodes. Not
  tried: no app on the reader has one.

**The calls.**

| Call | Direction | What it says |
|---|---|---|
| `Native.access(again)` (`CanvasHost::access`, `Presenter::reader_access`) | exact2 tells, with each stream, only while a service is on | Null while nothing changed. Else the statement's number; the surface whose window the nodes are in (0: the page's); 1 when the tree is told whole; the route that shows and its title; a count of changes, four words each (a node, 0 for the view; what changed: bit 0 its subtree, bit 1 its text, bit 2 its state, bit 3 it scrolled, bit 4 it is a live region that speaks, bit 5 its testId; how far a scroller moved, x and y as float bits); a count of nodes and for each, in reading order: its id, its parent's, its view, its role, its flags, its box in pixels, its range as float bits, its place in its set and the set's size, its table placement, five strings (name, value, description, testId, roleDescription), and its custom actions. `again`: the reader holds nothing and is told the tree whole |
| `Native.accessAct(id, action, value)` (`CanvasHost::access_act`, `Presenter::access_act`) | reader asks, on exact2's thread, and waits | A service acts on a node: 1 press (the presenter's own press at the node, the path a driver's `tap` takes), 2 hold (its context menu, as a held finger opens it), 3 scroll a scroller on by what it shows less a line, or step a range up, 4 back or down, 5 set a range to `value`, 6 start the node's drag out of the app (`ACTION_DRAG_START`, LLP 1094.000 D9). Whether anything took it |
| `Native.accessOff()` (`CanvasHost::access_off`, `Presenter::access_reset`) | reader tells | No service is on any more: exact2 forgets what it told |

**Actions.** TalkBack's double tap is `ACTION_CLICK` on the node, which is `accessAct(id, 1)`; the Up arrow's
is the system's Back. Accessibility focus is kept in `Access` and is not exact2's keyboard focus: neither
moves the other. A hosted field takes its own click as any `EditText` does, which gives it the input focus and
the keyboard.

**Events.** A statement lists what changed and only that is sent: a content change for the node whose subtree,
text or state changed (a checked or selected state as a state-description change; a tab that became selected
also sends `TYPE_VIEW_SELECTED`), `TYPE_VIEW_SCROLLED` from a scroller that moved, and a content change from a
live region, which is what TalkBack speaks one by. More than twelve changes, or another window's tree, is told
whole: one content change of the view. A live region that came to say something is still listed then, also
when it changed while a menu or an alert was open over it. The route is the root's pane: its title (the top
app bar's) is the root's pane title, which Android announces when it changes.

**With no service on, nothing is built.** `Owner` asks for the tree only while `AccessibilityManager` says a
service is enabled (or after a driver asks for `tree --ax` via `ExactActivity.axAsk`); with neither,
`Native.access` is never called, the presenter makes no tree, and the root is a plain frame with no provider.
Cold start, twenty launches each in alternating blocks on a Pixel 10 Pro XL, the build before this work (an
older main, `a0600e637`) against the build with it: Shelf's median 92.0 ms before and 94.5 after (quartiles 86
to 97 and 89 to 98), Caltrain's 88.0 and 88.0. With a service on, a scroll is a statement of the whole tree
every frame; that is not coalesced.

**`tree --ax`** (`AgentDrive`, `ExactActivity.ax`, `Access.ax`). The Linux handler has no window and answered
"no AT-SPI tree". The reader answers a driver as it answers a service: exact2 is asked for the tree, and each
node's own `AccessibilityNodeInfo`, the object Android hands a service, is read back on the main thread in the
order a service walks it (a hosted field's from the field's own view; the open surface's window where one is
open). An in-app read and not `uiautomator dump`, because the dump cannot say a heading, a role description, a
range or a live region and cannot be joined to a view. It follows the provider's own child lists, so that a
client outside the app is served the same nodes was checked apart, with `uiautomator`. `scripts/agent-ax.mjs`
has Android's row of the per-platform table (LLP 1115.000 D14.4).

`verify android` reads this tree once at each screen it visits, with TalkBack left as found, including a test
end on an open alert, beside the `alert` finding. While an alert, menu or select window is open, the walk
covers only that window, so `verify` keeps its findings and reports coverage incomplete rather than judging
`outside-modal`.

A page-window read lists in `coverage.excluded`, each with its owning view's `id`, the hosted `WebView`,
`NativeView` and hatch views that a service can reach and `Access.ax` does not read (`Natives.hostedForAx`).
Such a view is visible and unparked, is not wholly clipped where `NativeBounds` (an iframe's `FrameWindow`)
projects it, sits under no `IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS`, and is important for
accessibility, has a node provider, or has such a descendant (`viewExposedForAx`, at most 1,024 child lookups,
failing closed). A request that names a `target`, as `expect name` and `tree --ax <target>` do, keeps only the
target's ancestors and descendants (`axTargetScope`) before the eight-entry cap; the walk stays whole.

The reader replies `spanned` when the tree it holds is older than the stamp: a stream held back for a native
view's copy (`Natives.prepare`) holds the accessibility and field statements that came with it
(`ExactActivity.axBehind`). The driver then reads again, at most twice. It also reads `state` before and after
the walk and reads again when the surface or the top sheet moved between them, and it checks a surface
window's walk against `state.surface`: the window, an alert's root, and the rows the window shows. The reader
reports no in-page modality, so the driver takes it from `state`: an open modal dialog
(`state.surface.modal`), else the presenter's top sheet (`state.bars.sheet`), above which each non-modal
surface in `state.surface.open` is presented. Each is judged, and `ax.modal.presented` names those a returned
element lies under. A row of a surface window's `state.surface` counts as shown only when it says `visible`.
Where that state cannot be read or the modal cannot be joined, coverage is incomplete.

`x_log_access=1` (a launch extra) logs each statement, each node a service focuses or acts on and each event
sent.

**Seen on a Pixel 10 Pro XL (Android 16, TalkBack 17.0.1), 2026-10-12.**

- *With TalkBack off, from outside the app* (`uiautomator dump`, `uiautomator events`): Shelf's library, its
  add form, a book's page, a row's menu and the alert each serve the nodes above in reading order, the fields
  in their places with their names as hints, the Up arrow as "Navigate up", the tabs with their selection;
  `apps/unsaid`'s checkbox and switch change their checked state on a tap and send one state change each from
  their own node; a finger's scroll sends a scroll and a content change from the list; a route sends its pane
  title. `tree --ax` through the carrier returns the same, joined to the views.
- *With TalkBack on*: TalkBack found the tree and put its focus on the top app bar's title, "Library", with
  its rectangle on the title's box; when the add form opened it moved its focus to "Cancel", the first node of
  the new screen.
- *Not seen.* TalkBack reading a screen from top to bottom, its double tap, its scroll action, its focus in an
  alert or a menu, and anything it says. A touch or a key sent by `adb shell input` does not reach TalkBack on
  this phone: it goes to the app as a plain touch (a single injected tap pressed a button with touch
  exploration on), so TalkBack's own gestures could not be made from a shell. Its speech is not in the log
  without its developer setting. A person with the phone, or a virtual input device (`uinput`), is what it
  takes.

**Short of D13.**

- The two role descriptions, `Tab` and `link`, are English words: the reader has no strings by language, and
  Material ships its own "Tab" in each.
- A swipe row's trailing action (Shelf's Delete) is no node and no custom action; the row's menu has the same
  action.
- A polite live region that arrives with a new route is spoken once where the app has no top app bar, since
  the route is known by the bar.
- `tabindex` and other authored order: the kernel's tree order is the reading order, and nothing else is read.
- Braille, Switch Access and Voice Access get what the nodes give any service (names, roles, click, scroll);
  none was tried.
- The reader's `performAction` (click, long click, scroll, set progress) was reached on the phone only for
  accessibility focus; the presenter's side of each is tested (`presenter/access_tests.rs`).

