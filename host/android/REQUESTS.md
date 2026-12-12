# Android channel out and request kinds

Reference moved from [README.md](README.md): the presenter-to-reader request channel, all request kinds,
detached-activity handling, live activities, haptics, and file pickers.

## The channel out (LLP 1115.001 D5)

Every other call here goes from the reader into exact2. What an app asks of the platform goes the other way,
and all of it takes one channel: exact2's presenter **queues a request and wakes the reader**, the reader
**takes the queue and acts on the main thread**, and a request that has an answer is **answered or cancelled
later**: by its id, or by the call the table names for its kind. No capability has a call of its own to ask
through.

- **The wake** is the one the reader already waits on: the first descriptor of `Native.fds()` (the executor's,
  which a data source's replies also wake). A request does not wait for a paint: a haptic changes no pixel,
  and a frame may carry no stream. Whoever holds the host (`Owner` on exact2's thread, else `ExactView` on the
  main thread) calls `Native.requests()` after every turn and whenever that descriptor wakes it, and hands the
  words to the main thread (`Owner.asked`, `ExactView.asked`), where `Requests.perform` acts on them.
- **The words** (`Native.requests(): IntArray?`, null when nothing is asked). For each request: its kind, its
  id, the count of words that follow, then those words. A string is its count of bytes and then its UTF-8
  padded to whole words, low byte first, as the op stream writes one. A reader skips a kind it does not know
  by its count. Ids start at 1 and are never reused.
- **An answer** is `Native.answer(id, String?)` on exact2's thread (`Exact.answer`): the answer's text, or
  null when the request was cancelled. An id that waits for no answer changes nothing. When a reader is made
  again, exact2 cancels what the last one was asked and never answered, and tells the new one the state again.
  A few kinds are answered through another call, which the table names: a package's picture
  (`Native.picture`), a presence check (`Native.presence`), a drag (`Native.liftBegan`, `Native.liftEnded`), a
  live activity (`Native.activities`) and a video's picture in picture (`Native.media`).

| Kind | Request | Words after the count | What the reader does | Answer |
|---|---|---|---|---|
| 1 | open a link that leaves the app | a string: an absolute `http`, `https`, `mailto` or `tel` URL, a URL of a scheme the app declares (LLP 1133.024) or `app-settings:` (exact2 lets no other through) | `ACTION_VIEW` for the web and a declared scheme, `ACTION_SENDTO` for `mailto:` and `sms:`, `ACTION_DIAL` for `tel:`, the app's page in Settings for `app-settings:`. No Custom Tab, which is a library's | `opened`, or `failed` when the platform starts no activity for it, which exact2 journals |
| 2 | a haptic (`haptic()`, a pressable's `-exact-press-haptic`) | one word: 1 `selection`, 2 `impact-light`, 3 `impact-medium` (and `impact`), 4 `impact-heavy`, 5 `impact-soft`, 6 `impact-rigid`, 7 `success`, 8 `warning`, 9 `error` | `View.performHapticFeedback` | none |
| 3 | `copyText` | a string | the clipboard (`ClipboardManager`) | none |
| 4 | `share` | one word saying which of the three the app gave (bit 0 the title, 1 the text, 2 the URL), then three strings: title, text, URL; then each file's `app:/` path, a string each, to the end (LLP 1094.000 D7) | the Sharesheet (`ACTION_SEND`, or `ACTION_SEND_MULTIPLE` for more than one file, in a chooser) | `shared`, `dismissed`, or why it could not be shown; exact2 journals `share: shared`, `share: dismissed` or `share: refused: …` |
| 5 | whether Back has somewhere to go in the app (D6) | 1 or 0 | enables the activity’s Back callback until a hosted view installs its dispatcher | none |
| 6 | the software keyboard | two words: 0 hidden, 1 shown for an `input`, 3 for a `textarea`; then the hosted field it is for (D8), or 0 for a field exact2 paints | for a hosted field, that `EditText` takes the focus and shows its own keyboard (`Fields.focus`); else `Keys.show` | none |
| 7 | the top layer's surface (D10; [PRESENTATION.md](PRESENTATION.md)) | its serial; what it is (0 it closed, 1 an alert, 2 a menu); flags (bit 0 Back and Escape dismiss it, bit 1 a tap outside does, bits 2 and 3 the corner a menu grows from: its right side, its bottom); where its window goes in the activity's window and its size (x, y, width, height, pixels; an alert's place is the platform's); its container's corner radius and elevation in pixels, as float bits; a count, then that many words: its picture, an op stream of its own | makes, repaints, moves or dismisses that surface's window (`Surfaces.told`) | none by id: what happens in the window is told by `Native.surface` |
| 8 | whether a displayed element says `wakelock="screen"` (LLP 1125 D11) | one word: 1 or 0; a reader's view starts at 0, so a reader made again is told only a 1 | `View.setKeepScreenOn` on the reader's view, so the screen stays on while its window is shown | none |
| 9 | a date or time control's picker (LLP 1115.001.000 D1) | the control's node; then five strings: its kind (`date`, `time`, `datetime-local`), what it shows now, its `min`, `max` and `step`, each as HTML writes it; then its `accent-color`, opaque ARGB, or 0 for none; then its scheme, 0 for the device's, 1 light, 2 dark (LLP 1034 §8) | asks the node's Kotlin hatch (D3), then shows the activity's `pickers`: Compose Material 3's where the app links it, else the framework's dialogs ([HOSTED-VIEWS.md](HOSTED-VIEWS.md)) | the value chosen in HTML's form, which exact2 sets as a person's choice (`input`, then `change`), or null when dismissed; exact2 journals `picker: dismissed for <node>` |
| 10 | the moments the app's Kotlin hatches hear, and what their clock and input call back (LLP 1115.001.000 D4) | for each, led by its scope: 1 the app or 3 a node, then its moment (0 built, 1 changed, 2 ended), the node, its box (four floats as bits, the document's points), its word and `id` as strings, the count of its `data-*` words and each name and value; 5 a tick, its ticket, the clock (an `f64`'s bits, high word first) and the commit; 6 an `after`, its ticket; 7 input, its ticket, the node, then 1 and a pointer's phase, points and whether it was handled, or 2 and a key's `key`, `code`, down, repeat and handled; 8 a ticket that ended with no call (an observer whose node ended, or every ticket at a reload), its ticket (`hatches/reader.rs`) | calls the app's `exact.app.Hatches` (`HatchReader.told`); for 8, drops what it would have called | none: what a hatch asks goes by `Native.hatchAct` |
| 11 | an app module's asynchronous call (LLP 1067.000) or a package request (LLP 1133.001 D5) | one string containing the request JSON | `Extensions.call` starts the app’s `later` or routes a named request to its package (see [PACKAGING.md](PACKAGING.md#module-implementations-llp-1133001-d5)) | the reply’s JSON or a rejection with its error name and message. `Native.picture` answers an admitted picture with a bitmap or an error code |
| 12 | a presence check (LLP 1133.010 D8) | a string: the check's JSON, as `PresenceAsk::json` writes it | the bound authenticator's prompt, then the read of a stored item (`Presence.check`) | `Native.presence` with the check's `call` and its status, never by the request's id |
| 13 | the session's orientation lock (LLP 1133.029 D6) | 0 for none; or 1, the orientations its types allow as bits (portrait-primary 1, portrait-secondary 2, landscape-primary 4, landscape-secondary 8), whether a holder says `natural`, whether one says `current`, a count, and for each holder its node and its word as a string | sets the activity's `requestedOrientation` (`Orientation.told`): the manifest's mapping for the set, `locked` for `current`, the manifest's value for none; on a display 600 dp wide or wider only `current` | none by id: `Native.orientationApplied` reports what was asked, for `state.orientationlock.applied` |
| 14 | whether a canvas receives pad input (LLP 1133.022 D4) | one word: 1 or 0 | observes controller buttons and joystick motion, consuming them only while 1; Android's fallback keys always pass through for navigation | none |
| 15 | a GPU surface's haptic message (LLP 1009 D10) | the canvas's view id (a surface id is its module's, and two modules count from 1), then a string: the message's JSON as `exact_gpu::haptics` writes it (a texture's `intensity` and `sharpness`, its stop, or a pattern); exact2 sends a stop when the surface goes | `SurfaceHaptics`, on the vibrator ("Haptics", below); nothing while the activity is paused | none |
| 16 | Contract sound operations | a JSON string: asset `files`, `reset`, monotonic `submitted` seconds and `ops` (play 1, end 2, change 4), each with a voice id and `at` in monotonic seconds; play has a sound index, gain, rate and pan, change has optional gain, rate and pan and a ramp in seconds | `SoundOutput` opens `libexact_sound.so` at the first play; AAudio runs the shared mixer against its speaker timestamp; the existing focus owner applies `audio_session` | no answer; `state.sounds.output` reports AAudio in live drives and `"agent"` in seekable drives |
| 17 | open an auth session | three strings: the granted authorization URL, callback endpoint and state; then 1 for a logout, else 0 | opens Auth Tab for custom-scheme and HTTPS callbacks when Exact can target a supporting browser before launch (the default or sole available browser, Chrome 137+); otherwise—and on a disappearing-default retry for custom-scheme callbacks—custom-scheme callbacks fall back to a Custom Tab, plain browser or browser chooser returning through the scheme filter (a Custom Tab for the default or sole browser opens once that browser's Custom Tabs session is bound with the application context and asked for off the main thread, or after one second without it, and the session stays bound for the wait), and HTTPS callbacks fall back to a plain browser or browser chooser returning through a verified App Link; keeps the ten-minute wait, and whether it is a logout's, across activity recreation in the live process so a callback or Auth Tab result can complete it (recreating without a callback after `onStop` still cancels on resume a non-Auth-Tab wait whose session has not reported its tab) | `opened` acknowledges the wait without settling; `callback:<url>` delivers a custom-scheme Auth Tab `RESULT_OK` URI (and an HTTPS Auth Tab `RESULT_OK` when another wait shares the endpoint or the URI fails Android's single-state/no-userinfo pre-check) directly to that request's ticket so the runner validates and settles it, while a non-ambiguous HTTPS Auth Tab `RESULT_OK` uses `Native.open`; a live Auth Tab `RESULT_OK` clears `stopped` on live waits at that endpoint only after matching its own wait's endpoint and claim, while results for unknown or retired request codes are discarded before mutating any live wait; `unavailable` (501), `failed` (502, including an Auth Tab `RESULT_OK` with a missing, unclaimed or wrong-endpoint URI), or `cancelled` (499 on an Auth Tab `RESULT_CANCELED`—posted one main-looper turn after resume, kept across an intervening pause, and delivered on the owner thread's handler queue beside `Native.open` rather than through `OwnerReplies` so any queued `singleTask` callback intent runs `Native.open` strictly ahead of cancellation and the runner confirms settlement (200 or 502) before cancellation applies, while Back before `onStop`, an ordinary `singleTask` link or a wrong-state intent cancels on that return—a session's `TAB_HIDDEN` while the activity is resumed, before or after `onStop`, posted 500 ms later and answered the same way, and dropped when `onMinimized`, `onUnminimized`, `TAB_SHOWN` or a callback at the endpoint lands first—the session's loss while the activity is resumed after a return after `onStop` or a pending `TAB_HIDDEN` close it held—a return from another non-Auth-Tab wait after `onStop` without a callback, the bound, or no attached activity); returning to the activity without an Auth Tab result keeps an Auth Tab wait, and once a session has reported its tab a return keeps a Custom Tab wait, and a minimized tab's `TAB_SHOWN` and `TAB_HIDDEN` say nothing until `onUnminimized`; before the session reports, when it reports nothing, or once a refused, stalled or lost service or a callback at the endpoint unbinds it, the return-after-`onStop` rule applies; for any other non-Auth-Tab wait, a pause without `onStop` (such as a permission dialog or a Custom Tab without a session closed before the activity stops) keeps the wait on that resume, and it still ends on a callback, a later return after `onStop` without a callback (499), app release or supersession, or the ten-minute bound; manifest intent callbacks always arrive through `Native.open` and the runner checks them by endpoint and state, or gives a return with none of `state`, `code`, `error`, `id_token` and `access_token` to the oldest live logout at its endpoint (LLP 1069.006 D5a); a stale intent callback consumes the return without ending the wait |
| 18 | a file input's `showPicker` (LLP 1069.002) | the input node, `multiple` (1 or 0), the count of `accept` types, then each type as a string | the system photo picker when its filters fit and it is available, otherwise `ACTION_OPEN_DOCUMENT`; offers HEIC/HEIF for conversion as below and copies the selected URIs into the app's cache off the UI thread (`FilePicker`) | a JSON array of `{path, name, type, extension, extensions, converted, name_type}` records: staging path, display name, nullable MIME type and storage extension, the chooser's mapping of extension tokens to MIME types, whether conversion occurred, and Android's MIME for the display-name suffix. Null or an empty array cancels; other text is a refusal reason. The presenter copies into `app:/tmp/picked/`, removes the reader's copies, and fires `change` or journals the refusal and fires `cancel` |
| 19 | end an auth wait | one word: the request id from kind 17 | removes the wait; the browser owns its tab | none |
| 20 | a signed update activated with its own assets (LLP 1030.006 D1, D5) | the generation's asset directory as a string, empty for the APK's | opens every video and page again, and the next sound batch its files, under `Native.assetRoot()` (`AssetRoot`); calls `Native.drew()` after its next drawing, which makes the new generation's boot good | none |
| 22 | the active `head` title (LLP 1048.003 D1) | a string, including an empty string, or no words when no active `head` sets a title | sets the activity's window title, restoring the activity's original label when no title is set | none |
| 23 | a node's drag out of the app (LLP 1094.000 D7) | the node; its box (x, y, width, height) and the finger (x, y) in the view's pixels; 1 when an assistive service started it, else 0; two strings, text and URL; the files' count, then each file as the node names it (a shipped `assets/` name or an `app:/` path) and the name it is offered under; its formatted text, a string; its pictures' count and each, a string; then the lift's number (LLP 1094.000 D16) | `DragOut`: each readable file as a content URI of `Files` (with formatted text (`DragOut.clip`, LLP 1094.000 D19), each file's item also carries its assigned part as a `Spanned` and `htmlText`, if any; with no file, one item carries all of the formatted text with the first readable picture as its URI and each later readable picture as its own item, and the drag's `text` then makes no item), then the URL and, without formatted text, the text as `text/plain` items, in `View.startDragAndDrop` with `DRAG_FLAG_GLOBAL`, `DRAG_FLAG_GLOBAL_URI_READ` and, for a service's drag, `DRAG_FLAG_ACCESSIBILITY_ACTION`; the shadow is the window's picture of the box (falling back to a plain translucent card where the window cannot be copied), or one blank pixel for a service's drag | none by id: `Native.liftBegan` once the platform began the drag, and `Native.liftEnded` when it ended or was refused, each by the lift's number; a file it cannot read and a drag the platform refuses are journaled |
| 24 | a live activity's send or the source's first read (LLP 1126 D13) | a string: `{"ticket", "command", "args"}` as the runner wrote its `exact-activity:` body, or `{"enumerate": true}` | `Activities`: posts, replaces or cancels the activity's ongoing notification (its tag the activity id), which asks to be promoted to a Live Update | `Native.activities` with `{"ticket", "status", "body": {"id"}}` or `{"ticket", "status": 400, "error"}`, then the list `{"activities", "frequentPushesEnabled"}`, never by the request's id |
| 25 | a video's picture in picture (LLP 1042 §9.3) | to enter it, five words: the video's node, its allocation's slot and generation, and its session's low and high words; to leave it, none | pins the activity with that video's player above its page, or expands it (`VideoPictureInPicture`) | none by id: a failure is the video's `pictureinpictureerror`, told by `Native.media` |
| 26 | `showFile` (LLP 1069.012) | two strings: the file's `app:/` path and its title | `ACTION_VIEW` on the file's content URI of `Files`, with a read grant | `opened`, or why it could not be shown; exact2 journals `showFile: opened` or `showFile: refused: …` |
| 27 | cancel a retired package picture request (LLP 1145 D5) | one word: the request id from kind 11 | marks the request retired on the owner thread and cancels its in-flight `CancellationSignal`, then clears the marker on the main thread | none |

Kinds 5, 6, 7, 8, 13, 14 and 22 are statements of the app's state, told when it changes and anew to a reader
made again. `Presenter::tell_shell` reads them as the queue is taken. Back, the wake lock, the orientation
lock and the window title are read after a commit. Opening or closing a surface also updates Back. None of
these statements are read during a scroll's own frames.

**With no activity** (the last one is destroyed and the process runs on, so `Owner.asked` is null) the queue
goes to `Requests.detached`. No UI can open, so a request that needs an activity is settled at once: a link is
`failed`, a sign-in `cancelled`, a share and a `showFile` are refused as `activity unavailable` (`share:
refused: activity unavailable`) and a file input as `file picker: activity unavailable`, a picker is
dismissed, a drag is refused and journaled, and a video's picture in picture is its `pictureinpictureerror`.
Module calls, presence checks and live activities' sends go on to code that outlives the activity and answers
in its own time: one that needs an activity says so in its answer. What exact2 only tells is dropped.
`DetachedRequestsTest` has a row for every kind: what exact2 hears of it, or that exact2 waits on nothing for
it.

**Live activities** (LLP 1126 D13). A `live_activities` row with an `android` mapping is an ongoing
notification (`Activities.kt`; the mapping is docs/reference.md's "Live Activities"). The build writes the
bake's `reach.androidActivities` as `res/raw/exact_activities.json` and adds `POST_PROMOTED_NOTIFICATIONS`;
the presenter links the sends only then. Each post asks for promotion by
`Notification.EXTRA_REQUEST_PROMOTED_ONGOING`, the extra the framework's 36.1 builder method and AndroidX's
set, so no version check guards the request; the chip's text (`setShortCriticalText`) and `ProgressStyle` need
API 36, and below it the progress is `setProgress`. An activity is `promoted` when its posted notification
carries `FLAG_PROMOTED_ONGOING`. The list is read from `getActiveNotifications()` at the source's first read,
after each send once the system shows its post (`notify` takes effect a few main-thread turns later), at
`onResume` and when the window regains focus, so a cold start relists the activities and one the person
dismissed leaves the list. `adb shell dumpsys notification --noredact` shows each post: its `flags`
(`ONGOING_EVENT`, `PROMOTED_ONGOING`) and extras (`android.requestPromotedOngoing`,
`android.shortCriticalText`, `android.progress`). The agent's drives force-stop the app, and Android cancels a
force-stopped app's notifications, so a drive that reads them back is a `--live` one, read while it runs.

For sound diagnostics in a debuggable APK, capture `adb logcat -v monotonic -s exact:D AAudio:D AudioTrack:D`
alongside emulator PCM and `dumpsys audio` / `dumpsys media.audio_flinger`. The `sound` lines give foreground
and focus changes, stream opens and closes, submitted cue times and the discard cutoff. While open, once per
second they give pending and native queued operations, live voices, drops, late starts, timestamp
availability, latency and underruns. These diagnostics are disabled in non-debuggable apps.

**Haptics.** Android names occasions, not strengths. Under its constants are a texture tick, a tick, a click,
a heavy click and a double click, and Exact's names choose by those: `selection` is `SEGMENT_TICK` (Android
14; `CLOCK_TICK` below), `impact-light` `CONTEXT_CLICK`, `impact-medium` `VIRTUAL_KEY`, `impact-heavy`
`LONG_PRESS`, `impact-soft` `TEXT_HANDLE_MOVE`, `success` `CONFIRM`, `error` `REJECT`. Android has nothing for
two of them: `impact-rigid` is the click `impact-medium` is, and `warning` is `REJECT`, as `error` is. The
system plays a haptic or not by the person's touch feedback setting.

A GPU surface's haptics (kind 15) need the vibrator, so the shell's manifest asks for `VIBRATE`, a normal
permission. A texture is a repeating waveform at an amplitude of its `intensity`, played again when the
amplitude changes, at most every 16 ms; of several surfaces' textures the strongest plays, its `sharpness` is
not played, and a vibrator without amplitude control plays no texture. A pattern is a composition of click and
tick primitives when every event is a transient and the device has both (Android 12, which says how long each
lasts): from Android 16 each delay counts from the previous primitive's start, before that from its end, so
its duration comes off. Otherwise it is a waveform on a 10 ms grid. It interrupts the texture, which plays
again when its last primitive or slot ends. Both use `VibrationAttributes.USAGE_TOUCH` from Android 13, so the
touch feedback setting applies; before 13 the reader reads that setting and plays nothing when it is off.

**The Sharesheet's answer** is as much as Android tells. The sheet says what was chosen to a sender it is
handed (a target; from Android 15 also its own actions, such as Copy): that is `shared`, though nothing says
the share was finished in the app chosen. A dismissal is not told: when the activity is in front again and the
sheet has said nothing for half a second, the answer is `dismissed`.

**Adding a kind.** In exact2: a variant of `presenter::Request` with the next number, its words in `encode`,
and where it is asked (`Presenter::request`, which wakes the reader); with an answer, a `Waiting` variant and
its arm in `answer_request`. Here: its number and its arm in `Requests.perform`, and `Exact.answer` when it
has one, which `Requests.detached` gives where no activity is there to. `DetachedRequestsTest` fails for a
kind without a row saying what exact2 hears of it then. Write the row above. What layout needs while it runs
(a field's metrics, D8) is not a request: a queue taken after the frame is too late for it.

**File inputs.** The photo picker is available from Android 13 or Android 11 with R extension 2. Older devices
use `ACTION_OPEN_DOCUMENT`. Extensions in `accept` map through `MimeTypeMap`; any unknown extension requires
an unrestricted document picker. The photo picker takes `image/*`, `video/*`, or both wildcards. Specific MIME
types and other lists use the document picker with `EXTRA_MIME_TYPES` when needed. The presenter checks each
delivered file against `accept`; an extension token can match by MIME when the name has no extension or its
extension maps to that MIME. Thus `.jpg` accepts a provider's JPEG named `photo.jpeg`, `photo.jpe` or `photo`,
but rejects `invoice.exe` and `scan.png`. `multiple` uses the photo picker's maximum (100 on the Android 11–12
backport) or `EXTRA_ALLOW_MULTIPLE`.

Imports use the result's temporary read grant, which lasts until the receiving task stack finishes ([Android's
file access documentation](https://developer.android.com/training/secure-file-sharing/request-file)). They
never take or release persistable permissions, so imports cannot evict an app's existing document grants.
Provider metadata, stream opening and copying run on the worker, including after the result callback returns.
Completion returns to the main thread before `Exact.answer`, including when no owner thread is configured.
Short generated filenames under `cacheDir/exact-picker/` hold staging copies; display names are metadata only.
At the next process launch the reader deletes that staging tree, including interrupted copies. Each allocation
recreates the root if Android has evicted it, without cleaning other imports. Display names are single path
segments, with separators and NUL removed and `.` and `..` replaced. The provider's MIME type is retained;
extension inference is the fallback when it supplies none. Kotlin carries its MIME mappings for both the
accept tokens and the display-name suffix into Rust's validation, and the storage extension follows the
delivered MIME independently of the display name. Rust imports the staged files off its owner thread and reads
at most 1 MiB for image dimensions; unsupported or unreadable metadata stays absent. The files have no host
size limit. A failed or stale selection removes its copies; a missing file input receives no event. Once
Change commits, its copies remain even if a timer or layout reports an error. A deferred event owns its copies
until it commits or is dropped. Path allocation survives runner replacement, including imports still in
flight. Neither picker asks for a storage permission. Pending results survive activity recreation; a request
delivered without an activity cancels and clears its wait. Process death ends the session.

A missing Photo Picker activity reports `file picker: photo picker unavailable; using document picker` through
the request channel. Rust journals it and keeps the request open while the reader falls back once to the
document picker. A real Back still answers null; a missing document activity refuses and cancels. Under the
agent the picker is held. HEIC/HEIF stays unchanged when `accept` allows it, including `image/*`; when D6
requires JPEG, Android's `ImageDecoder` applies orientation and encodes at quality 90 without the source
metadata. The result keeps the display name and carries `image/jpeg` plus an explicit conversion flag. Rust
validates every converted file by the JPEG copy's name, even when the original name has no HEIC suffix. A
specific list containing `image/jpeg`, `.jpg` or `.jpeg` uses the document picker with `image/heic` and
`image/heif` alongside the requested MIME types. A PNG-only filter offers no HEIC conversion. The converted
result must still meet `accept`. See Android's [photo
picker](https://developer.android.com/training/data-storage/shared/photo-picker),
[ImageDecoder](https://developer.android.com/reference/android/graphics/ImageDecoder) and [document
intents](https://developer.android.com/guide/components/intents-common#Storage).

**Not on it yet:** `saveFile` and the document-handle pickers (`showOpenFilePicker`, `showDirectoryPicker`,
`showSaveFilePicker`) are still refused, and the journal then says the channel does not carry them yet.
Accessibility events (D13) will take it too.

`x_log_requests=1` at launch (exact2's `EXACT_LOG_REQUESTS`) logs each request as exact2 queues it and as the
reader acts on it, with what `performHapticFeedback` returned: a haptic and a clipboard write show nowhere
else.

