# Android hosted views, pickers, hatches, and text fields

Reference moved from [README.md](README.md): date/time pickers, Kotlin hatches and data modules, Compose
module views, hosted input and lifecycle, and text fields.

## Pickers and hatches (LLP 1115.001.000)

**A date or time control's picker** (D1, D2). A press on an `input type="date"`, `"time"` or
`"datetime-local"` is request kind 9 (above). The reader asks the node's hatch first, then shows
`ExactActivity.pickers`: the shell's `MainActivity` gives Compose Material 3's `DatePickerDialog` and
`TimePickerDialog` (`app/src/compose`, on the device's dynamic colours where available, else Material's
baseline scheme, in a `ComposeView` added for as long as the dialog is up) when the APK links Compose, and the
framework's `DatePickerDialog` and `TimePickerDialog` (`FrameworkPickers`) when it does not. `datetime-local`
asks for the day, then the time. The build selects the shell's Compose pickers when the plan has such a
control: `agent-android.mjs` reads the plan's uses and passes `-Pcompose=1`. Each picker has its own lifecycle
and saved-state owners, destroyed when it closes. Both pickers offer Clear while the control holds a value
(the string is the reader's, `res/values*/strings.xml`), and Material's is in the control's `accent-color`
where it has one, its primary roles that colour's tones, including on Android 10 and 11. Under the agent a
press holds the picker instead (`type @date 2026-10-23`, `tap @date clear`, `tap @date cancel`).
`x_log_requests=1` logs each picker's first frame, from the request and from the touch (`Exact.touched`).

**The field** (D6) is painted by exact2 as Material's filled text field, for a text field, a select and a date
or time control alike. A date control shows its value as the device writes it: `Device.read` sends, with the
other settings, the patterns `DateFormat.getBestDateTimePattern` picks for the locale and the person's clock,
ICU's month and weekday names, eras and day periods, and the zero digit (`Device.dates`), and exact2 fills
them in. A field's `placeholder` is its floating label, painted by exact2; a hosted `EditText` keeps it as its
hint, in no colour, for TalkBack.

**Hatches** (D4, D5). The app's Rust hatches (`modules/linux`, or Rust in `modules/android`) run on this host
as on Linux: `canvas_jni!`'s `hatches` hands the host their install, they connect as the reader takes its
first requests after a displayed frame, and an overlay is painted as a canvas is, as a picture. Beside them,
Kotlin in the app's `modules/android` defines `class exact.app.Hatches : ExactHatches()` (`Hatches.kt`), which
hears the same moments for the same words (`app.json`'s for `android`) as request kind 10: `app`, `element`,
`elementEnded`, on the main thread. Its handle, `ExactElement`, has the node's word, `id`, box and `data-*`
words; `click`, `focus`, `blur` and `input(text)`, which cross by the node's number (`Native.hatchAct`) and
run between exact2's turns; and `view`, a text field's `EditText` where the reader hosts it; `host { context
-> view }`, a view of the app's own in the node's box, made for each activity and shown by `Natives` as
element kind 5 wherever the node is painted; and `diagnostics`. The module has exact2's clock and input:
`frames`, `after` and `observe`, each a ticket that `stop()` ends, told back as scopes 5, 6 and 7 of kind 10.
`picker(element, picker)` is asked as a hatched date or time control's picker opens: it may set the title, the
text-entry mode, the mode toggle, the days allowed, the 24-hour clock, or show its own (`ExactPicker.show`).
`apps/native-fixture/modules/android` is one: it logs every moment under `ExactHatch`, gives its `due` pickers
titles, no weekends and a 24-hour clock, and hosts a dial at `spin` that turns on exact2's clock and stops at
a tap. `bun scripts/exact.mjs hatch <word> <app>` writes the class for an app with an `android/` crate.

An app's optional native module views (LLP 1024) live in the same `modules/android` source directory. Their
Maven libraries are named in `app.json` under `host.android.maven` ("Maven libraries" below). For package
visibility, `host.android.queries` takes the same entries as a package's `manifest.queries`. An entry outside
the allow-list fails the Android build. For example, `[{"action":"android.intent.action.TTS_SERVICE"}]` lets
the app's Kotlin discover installed speech engines on Android 11 and later. Define `class exact.app.Modules :
dev.exact.canvas.NativeModules` with a `modules: Map<String, NativeModule>` roster; the APK resolves it only
at the first module view. Each module creates and updates its real Android `View`. `events(view, emit)` binds
before its first update; call `emit("change", value)` with a string value, `emit("message", payload)` with the
guest message, `emit("load", "")`, or `emit("press", "")`. A view reports focus with `emit("focus", "")` and
blur with `emit("blur", "")`. A live, eligible view can take or release focus even without a handler. Other
events need a handler on the node. Retired bindings and events for an old node allocation are ignored. For
content sizing, override `sizing(view: View, events: NativeViewSizing)` on the module or its package's
`ExactExtension`. Call `events.wrapContent()` to follow the view's Android measurement as its content changes.
For a size the module knows, call `events.intrinsicSize(SizeF(widthDp, heightDp))` with two finite positive
values, or `events.intrinsicSize(null)` to clear it. The kernel uses this preference on automatic axes. CSS
still sets the final content box.

### Kotlin data modules

An app or game answers `native.call` and `native.later` through `class exact.app.Module :
dev.exact.canvas.ExactModule()` in `modules/android`, the Kotlin counterpart to Apple's `ExactModule` (LLP
1067.000). `call` runs on the calling thread. `later` starts on main and defaults to answering with
`call(request)`. Protect state shared between those threads. The module receives the application Context and
stays with the Canvas session through rotation and backgrounding. Its `app` callback receives the root's data
words. Its timers and `app` run on the session thread. An orderly session end calls `destroy` once. List the
module’s install-time permissions in `app.json` under `host.android.permissions`. For example,
`["android.permission.DETECT_SCREEN_CAPTURE"]` lets it call
`context.activity?.registerScreenCaptureCallback(…)` on API 34 and later. The app shares the allow-list with
package fragments. Runtime permissions come from grant lines, and the map permission belongs only to the
package that declares the POI car service.

Changing the set in `host.android.permissions` flags a new APK at publication. Reordering the names has no
effect. Update admission uses the permission names in the merged manifest, including names supplied by
packages and Android libraries. Recording this full set changes the compatibility ID on rebuild when an
earlier bake omitted installed names, even for an app without this key. The rebuilt APK starts a new cohort.
Binaries already installed keep their receipts and continue to receive updates under their original
compatibility ID and permission checks.

See the [native module recipe](../../docs/recipes/native-module.md).

### Compose module views

A module may return a plain `ComposeView` with `setContent`. `ExactActivity` stays a plain `Activity`. The
first module view or hatch's `host` view installs lifecycle, saved-state registry, ViewModel store and Back
dispatcher owners on the reader's `Root` before attaching. Later views share them. Apps with neither kind
create no owners. Compose's window recomposer follows the activity's start and stop. Material pickers keep
their separate owners.

```kotlin
object HelloCompose : NativeModule {
    override fun create(context: Context, props: JSONObject): View = ComposeView(context).apply {
        setContent { Text("hello") }
    }
    override fun update(view: View, props: JSONObject) {}
    override fun destroy(view: View) { (view as ComposeView).disposeComposition() }
}
```
Register `"hello-compose"` in `exact.app.Modules.modules`. For an Android-only view, add
`{"tag":"hello-compose","hosts":["android"]}` to `app.json`’s `modules` and put `hello-compose width="100%"
height=48` under `if page.platform == "android"` with `page` bound to `exactPage()`. Packaging checks the
compiled factory map against the Android tags in the bake. The shell enables the Compose compiler and links
Material 3 with `-Pcompose=1` for a date or time control, or when a Kotlin file in the app's `modules/android`
or a bound package's Android sources imports `androidx.compose` or uses `@Composable`. The text scan can also
match comments or strings. A fully qualified use without an import or the annotation needs
`ORG_GRADLE_PROJECT_compose=1`. The environment property accepts `1` or `0` to override Kotlin detection. A
date or time control always selects Material 3. With neither use, the default APK links no Compose. Further
libraries go under `host.android.maven`; the [Maven
instructions](#maven-libraries-one-locked-verified-gradle-graph-llp-1133008-d8-item-5) cover the lock and
verification files. Give each ComposeView a stable, unique Android view ID when using `rememberSaveable`
across activity recreation. A module should dispose its composition in `destroy`, since its lifetime can end
before the activity's.

Home and return keep every mounted module view. The activity reparents it onto the new reader in the same
window. A view that observes its immediate parent can rebind that observer in `onFinishTemporaryDetach`. The
view's fields and Compose's `remember` and `rememberSaveable` survive. A node that leaves still follows the
module's `reset` or `destroy` path. Process death recreates the views and restores `rememberSaveable` from the
activity's saved state. Module views share a ViewModelStore. The activity retains it across configuration
changes and clears it on every other destruction. Use separate ViewModel keys for independent views.

**Back ownership.** A hosted view can use Compose `BackHandler` or `PredictiveBackHandler` directly. The
route, dismissible layers and hosted handlers share the root’s `OnBackPressedDispatcher`. System Back goes to
the most recently registered enabled callback. A sheet opened over a hosted handler closes first. Once that
handler is disabled, the route takes Back. From Android 14 the selected callback also receives gesture
progress and cancellation. Exact registers each layer when it requests presentation and keeps that
registration until dismissal. A hosted handler added inside the layer takes Back before the layer closes.

### Hosted input and lifecycle

A hosted view receives `dispatchTouchEvent` in its current painted content coordinates, inside its CSS border
and padding (LLP 1133.008 D8). The inverse of the allocation's full transform maps every pointer into the
view, including through scaled and rotated retained rows and animation layers. Returning false for
`ACTION_DOWN` declines the sequence; no module opt-in is needed. A tap reaches the view's normal click
handling. Exact's exclusive gestures retain their claimed directions. Without an Exact context-menu candidate,
the view receives down provisionally, so Android recognizes a native long click at its normal deadline,
including inside a swipeable row. A crossing in an exclusive Exact gesture's direction cancels the native
contact. An Exact context-menu candidate defers native delivery until movement, release or Exact's long-press
reply settles that claim. Declining the context menu admits native recognition while preserving Exact's
direction claims. An additional pointer cancels Exact's long-press timer, including while hit replies or
native admission are pending. An accepted down leaves the scroller watching: past touch slop on its axis, it
intercepts and the hosted view gets `ACTION_CANCEL`. A long press exact2 takes (its menu's, or a drag's that
lifts as the finger moves on, LLP 1094.000 D7) ends that watch for the rest of the contact; the moves that
come while the reader waits for exact2's answer wait with it. A hosted view or descendant that needs every
axis calls `parent.requestDisallowInterceptTouchEvent(true)` before the crossing move, as in any [Android
ViewGroup](https://developer.android.com/develop/ui/views/touch-and-input/gestures/viewgroup); the request
lasts until up or cancel (or `false`), and the maps package requests it on down. A control that needs one axis
while leaving the other to enclosing scrollers (such as a horizontal scrubber inside a `scroll
overflow-x="hidden"` under an authored drawer `pan`) declares it through `NativeModule.dragAxes(view)`
(`ExactExtension.dragAxes(view)` for package views: bitmask of `NativeModule.DRAG_HORIZONTAL` and
`DRAG_VERTICAL`, default `0`, without calling `requestDisallowInterceptTouchEvent` on down). When the first
sample past touch slop goes along a declared axis (`abs(dx) > abs(dy)` horizontal, else vertical), the hosted
view keeps the contact over an ancestor `pan` (including directions kept by CSS `touch-action`), same-axis
scrollers (including zoomable scrollers and caught shared flings) and sheets, latching once at touch slop;
undeclared axes still yield to scrollers and Exact, and exclusive Exact gestures (`swipe`, `transform`,
`height`, `group`/`lift`, a `pan` on the hosted element itself and a modal scrim) keep precedence
(`Presenter::reader_under` carries the four directional claim bits on bits 0–3 and their yieldable subset on
bits 4–7). A disabled view, declined `ACTION_DOWN` or `dragAxes == 0` falls through to the existing rule. An
`iframe`'s WebView never asks, so the reader asks it instead, once a contact, as a `ViewPager` asks a child: a
drag its page can scroll the way the finger went past the slop stays the frame's (`canScrollVertically`,
`canScrollHorizontally`), and one at the page's edge is the scroller's around it (LLP 1020.002 §11). The
hosted view continues to hear moves after a permitted crossing on an axis with no scroller. The perpendicular
axis may still choose an owner. A second pointer before interception gives the view the pinch and the rest of
that sequence. A down stops a running fling and reaches the hosted view. Declining the down leaves the
scroller's drag and velocity tracking intact, including when the down stopped a fling. A `modal` route's sheet
takes an up-and-down drag from a hosted view as a parent intercepts one: Material's `BottomSheetBehavior`
takes its drag in its `CoordinatorLayout`'s `onInterceptTouchEvent`, which a child's
[requestDisallowInterceptTouchEvent](https://developer.android.com/reference/android/view/ViewParent#requestDisallowInterceptTouchEvent(boolean))
forbids. Past touch slop the view gets `ACTION_CANCEL` and the sheet follows the finger, unless the view
disallowed interception or declared `NativeModule.DRAG_VERTICAL` before the crossing move; then the drag is
the view's and the sheet stays where it rests, whether or not it could move (`closedby="none"` with one
detent). The hit reply marks that claim as the sheet's (`Presenter::reader_under`, bit 8 of word 0). The sheet
decides once, at the crossing move: a view that passes `false` later in the sequence keeps the drag. A field
keeps a selection drag if it disallowed interception before the crossing move; otherwise scrolling gets that
move first. The reader holds events until the hit reply arrives and replays them in order, including
subsequent taps; a long press whose time came while they were held takes its place before the first of them at
or past that time. If more than 240 events await a reply, it releases a field's held down to Exact and replays
there, ignoring the late reply. Retirement or activity stop cancels the view's contact. The agent's synthetic
`tap … drag` still drives Exact; use real Android touches to exercise a hosted view. Zero-size service modules
are not part of this seam.

`NativeModule.lifecycle(view, event, state)` receives `ViewLifecycle`'s `CREATE`, `START`, `RESUME`, `PAUSE`,
`STOP`, `DESTROY`, `SAVE_INSTANCE_STATE` and `LOW_MEMORY` (LLP 1133.021 §9). A view made after resume first
hears create, start and resume. `CREATE` receives that allocation's saved bundle; `SAVE_INSTANCE_STATE` fills
a private bundle for activity recreation. A view reparented on return continues its existing lifecycle. An
allocation awaiting saved state gets a new view, so its `CREATE` receives that bundle. A reused view keeps its
lifecycle until it is destroyed. Package implementations receive the same callbacks through
`ExactExtension.viewLifecycle`. The maps package forwards them to [Google's
MapView](https://developers.google.com/android/reference/com/google/android/gms/maps/MapView). It saves the
last applied camera props beside the SDK state: restoration compares their numeric values and keeps the
person's camera unless the author changed a prop. Only changed fields are applied; changing the centre and
zoom together preserves the person's bearing and tilt.

## Text fields (LLP 1115.001 D8)

Painted text measures, fits lines and draws with the advances of a default Android `TextView` in the resolved
font at the displayed size (LLP 1085.000 §8). Each shaped font run makes one measurement call from the shaping
thread. Android 12 and later supply glyph origins when the face and ordered IDs match. For plain ASCII, if the
font can only adjust advances for the glyphs drawn, those widths already give every origin. Each shaping
thread remembers the last face inspected. With only a cluster width, it shares that width in proportion to
Exact’s advances. Android breaks greedily on these widths, like `BREAK_STRATEGY_SIMPLE`. The default
`TextView` can choose other breaks. Linux and Windows keep their existing metrics. Web layout parity on
Android holds up to text metrics. Run the comparison with `ANDROID_SERIAL=emulator-… bun test
host/android/reference/advances.test.mjs`.

Each `input` of a text type and each `textarea` is the framework's own `android.widget.EditText`
(`Fields.kt`), with no background of its own, over the container exact2 paints for it. No library: the one
subclass (`FieldText`) only says when its selection moves, which no listener of the class tells. The IME and
its composition, autofill's hints, the selection handles, the magnifier, the floating toolbar and the spell
checker come with the class. A field is an `EditText` whether or not it is focused, so nothing shifts when it
takes the focus. exact2's side is `host/painted/src/fields.rs`, `presenter/hosted.rs` and `canvas/field.rs`.

**Desktop Linux hosts nothing.** A shell that hosts fields attaches when it boots the host: Android's reader
does at `Native.start`, where the JNI finds `Fields.measure` (`canvas::field::attach`). No other host
attaches, and with no shell a field is measured, painted and typed into as it always was. A Markdown editor
(`markup="markdown"`) is not hosted on Android either: it keeps the field exact2 paints, typed into one key at
a time through this view's own input connection (`Keys`, `Native.key`), because an `EditText` shows plain
text.

**Measured during layout.** The kernel lays the field out. The text in it is the `EditText`'s to set, so its
size is the `EditText`'s to say: when the kernel measures a text control's text it asks its measurer
(`TextMeasurer::field_text`, the control-measurement seam's new hook; a host that paints its fields answers
nothing), and on Android that calls up into the reader, from the thread layout runs on, and has the answer
before it returns:

Fields.measure(size px, weight, flags, tracking em, line px, font file, axes, features, text, width px): Long

An `EditText` of that thread's own, never attached, is set as the field is (no background, no padding, no font
padding, the field's size, weight, slant, tracking, line height, face, axes and OpenType features) and
measured. It is made in the application context with the reading activity's theme: the thread outlives every
activity, so the field holds none. The answer is its width, height and first baseline in pixels. A single line
is as long as its text; a `textarea` wraps at the width offered. Each distinct question is asked once (a form
of twenty fields in one font asks two). It is no request (D5): that queue is taken after the frame. The
container's own insets are still the painter's (its border and padding, `field_chrome`); the `EditText` has
none.

**What exact2 tells** (`Native.fields(): IntArray?`, null while nothing changed; taken with each stream,
before the stream is drawn). A count, then for each live field, in tree order:

- its id; its **generation**, moved on when its node is renewed for another row's item (LLP 1078): the view
  then starts over, with no text, selection or undo of the last item's; flags (bit 0 it was painted and the
  box that follows is where it goes, bit 1 it takes no touch and no focus: disabled, or under a route that
  covers it); and the scroller whose rows it was painted among (0: none);
- its content box and the clip it shows through (x, y, width, height each, as float bits, in the view's
  pixels; a negative clip width: none), where the last paint put them;
- the count of the reader's edits that reached exact2, and the value the app shows as of it (a string as the
  op stream writes one);
- its look, twenty-three words: what it is (bit 0 a `textarea`, 1 a password, 2 disabled, 3 read-only, 4 no
  autocorrect, 5 no suggestions, 6 italic, 7 Enter submits, 8 another field follows it, 9 right-to-left, 10
  `inputmode` is a keyboard hint only, 11 underline, 12 line-through, 13 to 15 the underline's style, 16 the
  underline is `currentcolor`, 17 Material paints the placeholder as its floating label, 18 to 20 the
  line-through's style, 21 the line-through is `currentcolor`, 22 the underline has an offset); its keyboard
  (0 text, 1 email, 2 URL, 3 telephone, 4 digits, 5 a decimal number, 6 search, 7 none), from `inputmode`,
  else `type`; its capitalization (0 none, 1 sentences, 2 words, 3 characters); its enter key (0 unsaid, 1
  enter, 2 done, 3 go, 4 next, 5 previous, 6 search, 7 send); its `maxlength` (-1 none); its physical
  alignment (0 left, 1 centre, 2 right); the colours of its text, its placeholder, its caret, its handles and
  its selection (ARGB, as the roles resolve in its scheme: `FieldText`, `-exact-placeholder`, the accent for
  the caret, the handles and, thinned, the selection, with an authored `color`, `caret-color` or
  `accent-color` winning); its font's size in pixels, weight, tracking and line height (the computed font,
  whose own starting size is 16 by the device's font scale); the revision, start and end of the selection a
  command last set (`setSelectionRange`, `select()`); the underline's and the line-through's colour (ARGB) and
  thickness in pixels (0: the font's); and the underline's `text-underline-offset` in pixels;
- five strings: its placeholder, its `autocomplete`, its font's file, its axes (`'wght' 650, 'wdth' 75`; empty
  for none), and its effective OpenType features (`'tnum' 1`). The features combine `font-variant-numeric` and
  `font-variant-ligatures` with `font-feature-settings`, whose values win for tags they name. Measurement and
  displayed fields use the same features; an empty features string clears `fontFeatureSettings`, restoring the
  font's defaults.

A field a statement leaves out is gone, and its view with it. A field that was not painted (its row is out of
the page's view) keeps its view, its focus and its keyboard, out of sight.

**The keyboard's shape.** `type`, `inputmode`, `autocapitalize`, `autocorrect` and `spellcheck` are the
`EditText`'s input type: an email, a URL, a telephone, a number pad with or without a decimal point, a
password (masked; of digits with `inputmode="numeric"`), capitalization as said and none unsaid (the
platform's), autocorrect on for prose unless `autocorrect="off"`, and no suggestions with `spellcheck="false"`
(Android has one switch for the spell checker and the suggestions). `enterkeyhint` is the IME action. Unsaid,
a search field's is Search, a field with a `submit` handler's Go, and any other's the platform's own default
for a field: Next where another field follows it, Done where none does. A textarea's key is a new line unless
`enterkeyhint` names an action, which the keyboard then shows. `autocomplete`'s last token is autofill's hint
(`email`, `username`, `current-password`, `new-password`, `one-time-code`, `name`, `tel`, `postal-code` and
the address and card tokens); `off` takes the field out of autofill. `maxlength` is an
`InputFilter.LengthFilter`.

**Where a field is, and how it is drawn.** The view is put where its box was painted, for real: its handles,
its magnifier and the keyboard's cursor anchor are placed by the view's own position. It sits in a `Port` the
size of its clip (the platform hides a handle outside the field's ancestors, so it hides one the clip cuts),
and it moves with its scroller's rows as the reader moves them between exact2's paints (`Fields.place`). The
view system draws none of it: as for `Natives`, the field's own drawing is recorded into a `RenderNode` that
the stream draws in the field's place (op 28, kind 4: `NATIVE view 4 rect radii ""`, in the content box, after
the container's fill and border and under the clips around it). So a field stacks in tree order with what
exact2 paints. A field that invalidates (its caret blinks, a character is typed) has only its node recorded
again; Android frees a node's drawing when a paint leaves it out of the tree, so a field a stream draws again
is recorded again (`Fields.drawn`). A transform over a field draws it turned, scaled or sheared with its box,
and a touch reaches it through the same matrix (`Fields.intoField`), in a shared element too; the view itself,
whose position places the handles, the magnifier, the keyboard's cursor anchor and the bounds TalkBack
reports, takes the box's translation, rotation and scale about its corner, leaving only a shear upright and
unscaled, since an Android view can be turned and scaled, never sheared.

**Whose a touch is.** The reader's view still takes every touch. A down where a field is drawn is held, with
what follows it, until exact2 says what is under the point (`Native.under`'s third word: the hosted field the
node hit is, by exact2's own hit test). If it is a field, the one drawn on top where drawings overlap, the
touch is that field's from its down on, in the field's own coordinates, and exact2 hears none of it: the caret
lands under the finger, and a long press, the handles, the magnifier and the toolbar are the platform's.
Otherwise (a field is under a bar or a sheet) it goes to exact2 as any touch does. A drag that begins on a
field still scrolls the list around it: past the slop along an axis a scroller takes, the reader cancels the
touch in the field and scrolls (`Scrolling`), unless the field asked its parents to leave it its touch
(`requestDisallowInterceptTouchEvent`: a selection or a caret being dragged), as a ScrollView would.

**What the reader tells back**, on exact2's thread and in order:

| Call | When | What exact2 does |
|---|---|---|
| `Native.fieldFocused(id, generation, focused)` | the field took the focus (a finger tapped it), or lost it with no other field taking it | its focus follows, with the `blur`, `change` and `focus` that makes |
| `Native.fieldEdited(id, generation, seq, value, start, end, composing)` | the person's edit number `seq` left the field holding `value`, the selection at `start` to `end` (UTF-16 units), its text still composing or not | the field's text is that; `input` fires, with the selection and `isComposing`. An edit of a composition exact2 has ended or refused, its commit included, is told back until the field says that composition ended |
| `Native.fieldComposing(id, generation, composing, value)` | the field's text began to compose, holding `value` (before the edit that began it), or its composition ended: committed, cancelled, or finished where it stands because the field lost the focus or was made read-only or disabled (after any edit that ended it). Told at the input connection's call that made the change, so two in one turn are two | delivers `compositionstart` with the pre-composition text and holds the app's value while it composes; on end, delivers `compositionend` with the text the app heard the field hold before the held value is told back |
| `Native.fieldSelected(id, generation, start, end)` | the selection moved with no edit | kept for the next `input`; `select` fires for a range |
| `Native.fieldAction(id, generation, action)` | the action key, or Enter or Tab on a hardware keyboard: 0 Enter with no action, 2 done, 3 go, 4 next, 5 previous, 6 search, 7 send, 16 Tab, 17 Shift+Tab | Enter's `key` handlers, then `change` and `submit` for a single line, or a new line in a textarea, which keeps the focus; then, for a single line, `next` and `previous` move to the field after or before (the focus leaves where there is none), and `done`, `go`, `search` and `send` leave the field, which puts the keyboard away. Tab is the page's own Tab |
| `Native.fieldInput(id, generation, kind)` | IME input (0), a pointer down (1), or a hardware key that shows focus (2) | updates focus modality for pointer and hardware input; a state held on the field (LLP 1122 D8, `hold`, `holdState`) lets go |

What a call says of a generation exact2 has moved on from is dropped.

**Who owns the text.** The field does, while the person edits it. Each edit is counted; a statement says the
count exact2 has reached beside the value the app then shows. The reader takes a told value only when it
answers the field's newest edit and differs from what the field holds. So a commit that sets the value the
field already has changes nothing in it (its composition and its selection stand), and one that sets another
replaces the text where it stands (the field keeps its undo), puts the caret where it was among the text after
it, and restarts the keyboard. **The app's value never ends a composition** (LLP 1115.000 §5, ruling 6):
Android's keyboards compose ordinary words, so an action that rewrites what it hears without asking
`isComposing` would end every word at its first letter. The field says when its text begins to compose and
when that ends (`Native.fieldComposing`). While it composes exact2 holds a value the app writes and tells the
field its own text, which changes nothing in it; when the composition ends, committed or cancelled, exact2
delivers `compositionend` with the text the app heard and then tells the value the app shows, the last it
wrote, after the app has heard the text. The action key commits what is composing first. The rule is held at
exact2's side (`presenter/hosted_tests.rs`, `presenter/hosted_composition_tests.rs`) and has not been seen on
a phone. **Composing text is reported as it composes**: `input` fires for every change of the field's text,
the composing region included, as the web reports it and as an Android `TextWatcher` hears it. Android's
keyboards compose ordinary words, so reporting on commit (AppKit's way) would hold each word back until its
space.

**The focus.** exact2 owns it. A focus the app moves (`autofocus`, `focus()`, the action key's Next) reaches
the field through the keyboard request (kind 6, with the field's id): the `EditText` takes the focus and the
keyboard shows. A focus that leaves the fields (a press on a button, `blur()`, Done) hides the keyboard and
gives the focus back to the reader's view, so keys go on to exact2 (`Native.key`). Back closes the keyboard
first, which the system does itself for an `EditText`: the IME takes Back before the reader's callback. A
hardware keyboard types into the `EditText`; its Enter is the action key (a textarea's own new line) and its
Tab the page's. Off the fields, Tab, Shift+Tab and the four arrow keys (without Ctrl, Alt or Meta off a TV) go
to exact2 by name (`Keys.named`, `Native.namedKey`): Tab moves exact2's focus, while arrows reach `key=`
handlers and the focused control's or role group's default (directional focus search off a TV waits).

**A field that exact2 takes the focus from gives it up itself.** Two roads led the platform to move the focus
on its own, both seen with Shelf on a Pixel and both closed in `Fields.kt`. A field that is covered while it
holds the focus (a route pushed over its own: search, then a tap on a result) was only made unfocusable, which
dropped its focus and left its keyboard up and connected to it: the page on top sat under a keyboard that
typed into the field beneath, and Back left that page before it closed the keyboard. And a field that went
while it held the focus (Save in the add form) left the platform to focus the first field still in the window,
which told exact2 as a person's tap would: the library came back with its search field focused and the
keyboard up. In both the field now hands the focus to the reader's own view first, and the keyboard goes.

**A value the app sets is not the keyboard's to refuse.** A field's filters are the person's limits: its
`maxlength`, and the characters its keyboard's kind admits (a number field's key listener). An app's value
went through the second, so "12.5" set in `inputmode="numeric"` became "125" and the caret, placed by the told
value's length, was past the end: `IndexOutOfBoundsException` in `EditText.setSelection`, the process gone.
Shelf's own test of its pages field found it through the driver. An app's value now replaces the text with no
filter at all, and the caret is kept within what the field holds.

`x_log_fields=1` at launch (exact2's `EXACT_LOG_FIELDS`) logs each edit told to exact2 with its composing
region, and what the keyboard asks of the field's input connection (`setComposingText`, `commitText`, …).

Not built of D8:

- **`autofocus` on a page that opens does not take.** Shelf's add form names its title field and opens with no
  field focused and no keyboard; a tap on the field works. The cause is exact2's, not the reader's:
  `Presenter::after_commit` focuses an `autofocus` node only once it has a box, a display admits a box only
  after the frame that showed it (`display.allows`), and nothing commits after that frame, so the node is
  never tried again. Desktop Linux's display has the same hole.
- **The keyboard comes back by itself.** A person who puts the keyboard away with Back leaves the field
  focused, as the platform does. When exact2 later states that field's focus again (an alert or a menu closed
  and the focus went back to it; the activity came back from the background), the reader shows the keyboard,
  where a platform field keeps it down until it is tapped. exact2 cannot say "focused, keyboard down" on the
  channel (kind 6).
- **Seen once and not explained:** the action key moved exact2's focus to the next field, whose ring showed,
  while the platform's stayed in the first, so what was typed next went on into the first field. One run in
  eight of Shelf's add form, with Enter sent by `adb shell input keyevent`. `Fields.focus` asks the field for
  the focus and does not check that it took it.

- **A field's views are all made as its page appears**, on the main thread: about 0.6 to 1 ms a field on a
  Pixel 10 Pro XL (the `EditText`'s constructor is a third of it, then its input type, its first layout and
  its first drawing). The frame that showed `apps/unsaid`'s form of twenty-one fields took 26 ms, where the
  same page with painted fields took 5 to 8: one slow frame as the page opens. Cold start with a field on the
  first screen did not move (92 ms, as before). Making a view only once its field is near its port, or ahead
  of need while the thread is idle, would bound it.
- **A swipe row, a reorder grip or a `pan` under a field's touch does not get that touch**: exact2 never heard
  its down. A drag there scrolls or stays the field's.
- **A field inside a layer the reader animates** (a transition) is drawn moving, and its view is where the
  last paint put it until the next.
- **A font the app declares by its bytes** has no file to name: the field is set in the device's default
  family.
- **A password's own width** is measured unmasked, and a `textarea`'s min-content width is its max-content.
- **The Material container** (D9), the floating label, a field's place in TalkBack's order (D13: the
  `EditText` reports itself, with its text, its hint and its bounds, and nothing orders it among the painted
  content yet), a mouse's I-beam, and autofill's save UI.
- **`inputmode="none"`** keeps the keyboard down on focus; nothing else of an app's own keys is built.

