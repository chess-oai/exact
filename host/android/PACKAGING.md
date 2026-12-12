# Android packaging, builds, and modules

Reference moved from [README.md](README.md): building an APK, shared elements, TypeScript data modules,
package module implementations, and the locked Maven Gradle graph.

## Building an app

`host.android.urlSchemes` registers browsable links on the activity. `notes:///links?from=test` opens
`/links?from=test` at launch or sends one `navigate` while running. A location no pattern matches reaches
`notfound` when declared, at launch or while running; without that fallback it is refused. Use
`protocol_handlers` to receive the complete URL at a template’s `%s` (LLP 1038 D8).

### Shared elements

`sharedElement="photo"` with `-exact-layout-transition="-exact-spring(270, 33, 1)"` flies the arriving subtree
between matching names in one commit (LLP 1013.000). Rust supplies the curve; `SharedElements` retains live
RenderNodes, captures the displayed source before teardown, and re-reads the destination each frame. Native
row placement, scrolling and lowered ancestor transforms contribute to the boxes. The destination is revealed
with nearest scrolling; flight content takes no hits and is hidden from accessibility. Remove animations shows
the destination at once. A destination that stops rendering (`display: none`, a hidden route) ends its flight;
a route's hiding is read at every paint, since a crossing's end changes it with no commit.

Plain raster images interpolate their full fitted image rectangles in points, applying each decoded image's
crop afterward. A pending destination keeps the source raster, fitted at the destination's density. Symbols,
animated images, `visibility: hidden` images, images with tint, filter, mask, clip path, border, background or
shadow, and images rotated or turned by a negative scale (their own transform or an ancestor's) use the
live-subtree scale path instead: it draws the transform, where the raster would fly upright. The largest
corner radius is used while flying. Reversal preserves position, not velocity.

This supports in-page transitions. Separate native dialog panes and the platform's edge-stretch deformation
are not covered. Route zooms use the stage's container transform (below). The Android reader and Rust recorder
must be rebuilt together after a stream change.

### Build

bun scripts/agent-android.mjs build caltrain --apk

It needs the Android SDK (`ANDROID_HOME`, else `~/Library/Android/sdk` or `~/Android/Sdk`) with platform 37.2
and an NDK (`ANDROID_NDK_HOME`, else the newest under the SDK), a JDK (17 or newer) and the Rust target
(`exact setup` adds it to the pinned toolchain).

On AArch64, JDK 17 before 17.0.16, 21 before 21.0.8, and JDK 18–20, 22 and 23 can crash Gradle's JVM
([JDK-8335662](https://bugs.openjdk.org/browse/JDK-8335662)). `exact setup --check` reports the selected JDK,
and the build warns before Gradle starts. Set `JAVA_HOME` to a fixed JDK: 17.0.16 or later in 17, 21.0.8 or
later in 21, or 24 or newer. Setup leaves JDK installation and selection to you, as it does the Android SDK.
The warning does not change JVM options or disappear when you set a JIT workaround. After Gradle fails, a
matching `hs_err_pid*.log` in its working directory is named; check its date, since it may belong to an
earlier run.

`--abis x86_64` builds for an Intel emulator, `--abis armeabi-v7a` builds for 32-bit ARM phones, and
comma-separated lists (for example `--abis arm64-v8a,x86_64`) package multiple architectures. The default
remains `arm64-v8a`, including release builds. Install the selected Rust targets for the pinned toolchain
first. Each ABI gets its own app library, GPU modules and sound arm, with 16 KB alignment. TypeScript apps
need a Hermes bundle for each selected ABI. The pinned v6 release supplies Android arm64 only (Rust-data apps
need no Hermes bundle). For other ABIs, set `HERMES_LEAN_SYS_DIR_<target>` (for example
`HERMES_LEAN_SYS_DIR_x86_64_linux_android` or `HERMES_LEAN_SYS_DIR_armv7_linux_androideabi`) to a complete
Android bundle. The resolver validates its receipt, ICU archives and filters, and bytecode version against the
pinned host compiler. An arm64 or host bundle cannot substitute for it.

The build:

1. writes the app's launcher icon and TV banner, from its manifest's `icons` (LLP 1163 D6), as resources under
   `app/build/<app>/icons/res/`: from a square `maskable` PNG an adaptive icon, with a `monochrome` glyph as
   its themed layer; without one, a legacy icon from a square `any` PNG; and a banner from a 16:9 `any` PNG. A
   file its slot refuses (smaller than the slot, or a glyph with no transparent pixels) fails the build here,
   before anything compiles; and the launch theme in its `background_color` and with its
   `host.android.launchImage`, where it names either, under `app/build/<app>/launch/res/` ([the launch
   window](#the-devices-colours-llp-1115001-d4));
2. builds the app's `android/` crate for each selected ABI (arm64 by default). Development builds use
   `host-dev`. Release builds use the selected production profile. The crate is a cdylib whose source is
   `exact_painted::canvas_jni!(<the data source>, hatches = crate::exact_hatches())`, with a build script that
   bakes the plan and calls `contract::native::android_entry`, which writes the app's hatches' install
   (`hatches.rs`), launch list (`launch.rs`) and the plan's uses (`uses.txt`) beside it. Each `app.json`
   `launch` module must provide `android/launch.rs`; the list runs once before the host boots, with the app's
   cache directory available. `apps/caltrain/android` is the one to copy for an app whose data is Rust and
   `apps/shelf/android` for one whose data is TypeScript (three files each, and a line in the root
   `Cargo.toml`'s `members`). A game's is generated in its `.shells/` (`game/app/shells.mjs`). An app with GPU
   modules (LLP 1009; every game) is built as a Linux bake is (`buildBake`): the modules first, then the
   crate, whose bake records each module's product digest. The shared Linux/Android loader checks baked cards
   against that digest: on macOS, signed 64-bit Mach-O code omits the signature and normalizes its three size
   fields, matching the definition in `update/src/gpu.rs` through a parity-tested host copy; other files hash
   whole. Completed development receipts always bind the whole file. Both the process cache and Android's
   persistent cache distinguish these digests;
3. copies the library to `app/build/<app>/rust/jniLibs/<abi>/libexactcanvas.so`, the GPU module and each of
   `gpu.modules` beside it under its own name, the app's `assets/` to
   `app/build/<app>/rust/assets/app/assets/`, and a GPU module's shaders (`gpu/shaders/*.wgsl`, as a Linux
   bake packs them) to `app/build/<app>/rust/assets/app/shaders/`, where the host registers them from before a
   canvas is made;
4. runs `./gradlew :app:assembleRelease -Papp=<app> -PappDir=<the app's directory>` here (for a game also
   `-PappManifest=<its .shells/app.json>`, the manifest its shells resolved), with `-PappIcon` and
   `-PappBanner` naming the icon and banner it wrote, with `-PgpuModules=<file>,<file>…` naming the GPU
   modules: the APK then extracts its libraries and leaves the modules unstripped, since the host opens each
   by path and checks its digest; with `-Pcompose=1` for a date or time control or [Kotlin that uses
   Compose](#compose-module-views), which links Material 3; and with the Kotlin in the app's
   `modules/android`, its hatches and module roster, compiled in,

and prints the APK's path, `outputs/apk/release/app-release.apk` under the shell's build directory. A
development-trust APK at `host-dev` passes `-PdevelopmentApk=1`: R8 shrinks with the existing keep rules,
without optimization or obfuscation, and lint vital is omitted. It keeps the release build type and its
upload-or-debug signing configuration, with debugging disabled. `--release`, production trust and bundles
retain full R8 and release lint.

Each build has its own Gradle output and locks: the shell's build directory (`-PappBuildDir`), the reader's
(`-PcanvasBuildDir`), Gradle's project cache (`--project-cache-dir`) and Kotlin's session files, under
`app/build/<app>`, `canvas/build/<app>`, `.gradle/apps/<app>` and `.kotlin/apps/<app>` for an app of this
repository and under the app's own `target/android/` for one outside it, so builds of two apps at once do not
wait on each other or mix outputs. The library is stripped with the NDK it was linked with (`-PndkPath`).
Beside the APK, `exact-build.json` records when the build began, the selected ABIs, every app library and the
Kotlin it compiled: a drive checks every ABI’s inputs and refuses an APK older than its sources. Automatic
verification rebuilds and suggested rebuild commands preserve those ABIs. `--install` then installs the APK on
the device a drive would use (`--run`: and launches it). The package id and the label are the app's `app.json`
(`host.android.id`, defaulting to `app.id` with `-` as `_`; `app.name`), which the build passes to Gradle as
`-PapplicationId` and `-PappName`; the app module requires both. `--variant <name>` builds app.json's
`variants.<name>` instead, a package beside the plain one with its own label, icons and settings, into its own
build directories (`app/build/<app>.<name>`, an outside app's `target/android.<name>/`; LLP 1030.008).
`./gradlew :canvas:assembleRelease` builds the reader alone.

A component fixture may compile the real app's Kotlin with `ORG_GRADLE_PROJECT_modulesDir=<absolute path to
the app's modules/android>`. The default is the built app's own `modules/android`; this override avoids
copying a provider into fixtures.

Then `adb install -r <apk>` and `adb shell am start -n <app id>/dev.exact.app.MainActivity`, or drive it: `bun
scripts/agent.mjs android --reader --app <app> …` (below, "Driving the reader").

**An `exact new` app**'s `bun exact.mjs android` names Android in its `app.json` the first time and builds in
the workspace generated under `.exact/shells/` (`scripts/app-shells.mjs`), whose `android/` crate is Shelf's
shape with `exact_js_bake::build_android` for its build script; an app with its own workspace gains the crate
from `bun exact.mjs update` once its `app.json` names Android. That verb is `build <app> --apk --install`; its
`test android` and `agent android` drive the APK (`--headless`: the Linux host under `adb shell`), and `verify
android` runs the tests, reads each visited screen's accessibility tree once (`tree --ax`), runs `check` light
and dark on the first screen, test ends and relaunch, and checks each visited screen at Android's largest text
size (`fontScale 2.0`, 32 dp body) in process without changing device settings.

Release builds link the bake into the Canvas library by default. To reuse a compiled host, pass `--split-bake`
to one signed production build, for example `bun exact.mjs android --bundle --split-bake`. A signed APK takes
`--release --split-bake` and `EXACT_UPDATE_TRUST=production`. Use the same app directory and Cargo target.
When the native inputs match, Cargo reuses the host and each signed package carries its own identity and
compatibility receipt. Changing a variant’s base app ID can still cause a relink.

Standard development APKs and releases built with this flag use a separate read-only native image on supported
hosts. It contains the plan, compatibility document, widget plans and any Hermes bytecode and module receipt.
Android maps the image at launch. The split can carry bytecode a linked release would discard. A generated
shell supports this layout, as does an authored workspace with the matching build script and library entry. A
custom build script can opt in with `exact_js_bake::take_android_linked` or
`exact_bake::host::take_android_linked` at entry and return when it answers true. The latter helper takes the
names of the additional generated Rust files the entry includes. Unsupported hosts and builds with a
supplemental Rust bundle keep the linked layout. Cargo tracks the generated Rust and linker inputs and
rebuilds the host when they change.

**In a dev loop** (LLP 1122 D4): `bun exact.mjs android --run --url http://127.0.0.1:<port>/`, with the loop
(`bun exact.mjs web`) running, launches the app following it. By hand: give the launch the loop's page URL as
`x_dev_plan` (exact2's `EXACT_DEV_PLAN`), through `adb reverse` since the loop serves this Mac's loopback
only: `adb reverse tcp:<port> tcp:<port>`, then `adb shell am start -S -n <app id>/dev.exact.app.DevLoop --es
x_dev_plan http://127.0.0.1:<port>/` (`-S`: the environment is read once per process, so a running reader is
stopped first). The development APK follows this URL after a launcher or notification start, including after a
force-stop. Installing the APK again clears the selection. A badge shows which loop the reader follows and
when updates pause. If a USB or wireless reconnect drops the reverse, restore it with `adb reverse tcp:<port>
tcp:<port>`; the reader keeps polling. The reader polls it as the Linux display does (`CanvasHost`'s turn and
wakes): a plan the loop compiles replaces the running one with its state carried, as does the `app.ts` module
pair it compiles (the envelope's `module`), and the build channel brings the design server's live batches,
pins and `prefer`s, and registers the build, so the design tool sees it. A generation that offers a
replaceable Rust module's pair (an app naming `rust.module`) is refused with the URL loop's message and the
running app kept: the APK's Rust is baked in its library and its record's `rustMode` is `off`, so a Rust edit
needs a new APK. A drive takes the same URL as `--url` (`agent.mjs android --reader --url
http://127.0.0.1:<port>/ …`). Reader, live and headless drives reverse loopback ports for the app server they
start or use, the baked backend, the dev plan, the auth fixture and the update origin. Headless drives also
reverse an HTTP(S) `EXACT_PLAN`. Drives on the same adb server and device share mappings they create until the
last drive releases them. Mappings set up outside a drive are kept; a conflicting destination refuses the
drive. A production bake opens no build channel.

It builds on a Mac as on the Linux build box (tried 2026-10-12 with an SDK under `~/android`: platform-tools,
NDK 27.1.12297006, a JDK, and `ANDROID_HOME`, `ANDROID_NDK_HOME` and `JAVA_HOME` naming them). Gradle fetches
what the SDK lacks when its licences are accepted there: it installed build-tools 36.0.0 and platform 37.2 on
that run. The library goes into that APK unstripped (Shelf's is 69 MB there against 20.5 MB from the build
box), which changes nothing a person sees; a cold start is measured with the stripped one. Shelf also needs
the Android Hermes bundle, which `exact setup` installs.

## A TypeScript data module (LLP 1115.001 §5.2)

Shelf (`apps/shelf`) is the app that defines "Android works", and its data is `app.ts`. Its library
(`apps/shelf/android`) runs `exact_js_bake::build_android`, which uses the Linux host's JavaScript bake to
produce the plan and Hermes bytecode. The library links `exact-js` with the lean Hermes VM from the pinned
Ibex release's Android Hermes bundle, which `exact setup` installs and verifies as it does the other targets'
(LLP 1107 §4.1). One built from an Ibex checkout with `bun scripts/hermes-android.mjs build` takes its place
(`agent-android.mjs` hands it to Cargo). The local builder selects API 29, the oldest supported Android, for
both Hermes and ICU. An API-30 bundle can import `pthread_cond_clockwait`, which Android 10 lacks; changing
only the app's linker cannot remove that dependency. The headless linker continues to read the selected
bundle's API from `hermes-input-receipt.json`. The published v5 pin still names the API-30 archive. Replacing
it requires a new `expo/ibex` release and its verified archive digests; a local build does not publish or
change that pin.

**The Canvas host needed nothing for it.** It boots through the Linux host's own door
(`app::boot_presenter_with_painter`), so the module is made, activated after the first frame is recorded
(`first_pixel`), asked and answered as on desktop Linux and under the headless Android carrier; its replies
wake the reader by the descriptor it already waits on. With the reader's default (`Owner`) the host boots and
runs on one thread, so the VM never crosses one (`owner=0`, the benchmark's compare switch, boots on one
thread and runs on another after a first frame that may have activated the module: not tried with one). What
the reader lacked was outside exact2:

- **The network permission.** The shell's manifest asked for none, so a `fetch` failed at the name lookup
  ("failed to lookup address information"). It now asks for `android.permission.INTERNET` for every app it
  packages; what an app may reach is still its grants' to say. HTTPS and secure WebSockets use rustls with
  Android's trust manager: an explicit network security configuration controls trust; otherwise the phone's
  system and user-installed roots do.
- Storage needed nothing: `app:/data` is under the `XDG_DATA_HOME` the reader sets (the app's own files
  directory), and Shelf's library survives a force-stop and a cold start.
- The clock needed nothing: a book added on the phone sorts above the seeded ones.

**What it costs**, on a Pixel 10 Pro XL (Android 16) against Caltrain in the same session, 2026-10-11:

| | Shelf (TypeScript) | Caltrain (Rust) |
|---|---|---|
| APK | 20,531,755 bytes | 12,181,871 bytes |
| `libexactcanvas.so` in it (stripped, stored) | 20,232,952 bytes | 11,882,224 bytes |
| `classes.dex` | 267,980 bytes | the same |
| Cold start, `am start -W` after a force-stop, twenty each, interleaved | median 92.0 ms (quartiles 86 to 96; 79 to 101) | median 90.5 ms (86 to 94; 84 to 96) |
| Boot (`CanvasHost::boot`) | 15.7 ms | 16.6 ms |
| The host's first turn ends, after boot began | 26.2 ms | 24.0 ms |
| Resident memory with the first screen up (`VmRSS`) | 171.3 MB | 172.0 MB |
| Native heap (PSS) | 8.1 MB | 6.3 MB |

The VM, ICU and the JavaScript executor are 8.4 MB of the library. Cold start did not move past its spread:
three earlier sessions of twenty each, on earlier trees, gave Shelf 92, 89.5 and 91.5 ms and Caltrain 93, 94.5
and 92. Shelf's first turn is 2.2 ms longer than Caltrain's (2.5, 4.5 and 4.0 in those sessions); it holds the
first frame's paint and then making the VM, loading the module and asking it for `library` and `subjectWorks`,
and the two apps' first frames are not the same work, so that is a bound on what Hermes adds and not its
measure. The module's first answer (`library`, after a read of its file) is committed 27 ms after boot began,
**61 ms after the process started** (median of ten; 56 to 65), a few milliseconds after the first frame is
displayed (55 ms). Memory is one reading each, in each of four sessions, never more than 1 MB apart.

`x_log_journal=1` at launch (exact2's `EXACT_LOG_JOURNAL`, `host/painted/src/canvas/journal.rs`) writes the
app's journal to logcat as the host comes to hold each line, with the milliseconds since boot began: that is
how the times above were read (`adb logcat -v time`, from ActivityManager's "Start proc" line). Like every
launch extra, only a development build reads it.

Every build writes the data module's `console` lines to logcat, tagged with the app's package name (`adb
logcat -s com.example.app`), each at its method's priority (`console.debug` at debug, `console.log` and
`console.info` at info, `console.warn` at warn, `console.error` at error).

The published v5 Hermes bundle has ICU Unicode support but no `Intl` (LLP 1107 §4.1). An Intl-enabled bundle
with receipt-bound English ICU data enables Ibex's `NumberFormat` and `DateTimeFormat` and Hermes's ICU
`Collator`. Build one with `IBEX_DIR=/path/to/patched/ibex bun scripts/hermes-android.mjs build --intl`; the
Ibex builder must support `IBEX_ANDROID_INTL=true` and the ICU data tiers. The local build targets API 29.
Before `build` or `install` changes the current bundle, the Rust resolver checks the receipt schema, all
listed archives and headers, the bundled compiler and ICU filters against their digests, even when Intl is
disabled. JSI, Boost and base ICU archives must be listed. The candidate’s bytecode version must match the
cached host compiler. Run `exact setup` first to install that compiler. The published bundle continues to
build without Intl; the bake does not warn about a top-level Intl use.

## Module implementations (LLP 1133.001 D5)

An app that binds `@exact/notifications` can request permission and post local notifications. For
`showTrigger`, Android uses an inexact alarm to post the notification, even while the app is in the
background. Tapping an action brings the app to the foreground (LLP 1133.004.000 D4–D5).

A package that implements a module on Android (`"platform": "android"` in its `exact.json`, with its `class`
and its Kotlin under `sources.kotlin`) is compiled into the APK when the app binds it (LLP 1133.001 D4):
`agent-android.mjs` adds its Kotlin to the build (`-PextensionDirs`) with a roster it writes,
`exact.app.ExactExtensions`, and the permissions the app's grant lines derive (the bake's `reach.android`,
from `runner/src/device.rs`) and those the module names it calls derive under them (`permissions.txt`, from a
name's `derives`: `CAMERA` and `RECORD_AUDIO`, which no line derives alone) to the release manifest
(`-Ppermissions`). The class subclasses `ExactExtension` (`Extensions.kt`): `later(name, args, reply)` for
each source read and send (`later(name, args, preferred, reply)` under the agent; a list is answered as
`{"exact:answer": [...]}`, since a reply is an object), `release(name)` when a live source's last reader goes
and `release(name, args)` when one argument group's does, `dispose(ids)` for the handles of a reply the runner
dropped, `foreground(shown)` when the app goes to the foreground or leaves it, `preferred(values)` for the
agent's values, and `resumed()` when the activity is in front again, which is where it reads again what the
person changed in Settings, since Android sends no event for it. Its `ExtensionContext` gives the application,
the activity in front, `agent`, `now()` (the session's clock, the agent's under the agent), `label` (`main`,
the same at every launch), `data`, `cache` and `temporary` (the directories behind `app:/data`, `app:/cache`
and `app:/tmp`, the drive's store under the agent), `scratch` (whether they are a drive's store, which a drive
that binds the package still has: what an implementation keeps outside them it keeps apart from the app's by
this), `foreground`, `changed(topic)`, which asks the topic's readers again, `wake(event, args, id, ended)`,
which raises one of the interface's wake events and hears its outcome (LLP 1133.017 D8; `woke(id, outcome)`
too), and `requestPermissions(permissions, done)`: one platform request, answered by
`onRequestPermissionsResult`, or by the next resume when a recreated activity lost the result (LLP 1133.002
D9). Overlapping requests queue in order; identical permission sets share a result. `done` receives the set of
permission names the platform answered, empty when nothing was asked or the result was lost or cancelled.
Record a permanent denial only for a name in that set. `startActivityForResult(intent, failed, done)` starts
an activity over the resumed one and answers its result. Asked while the activity shows but is paused, as it
is when a permission dialog's answer arrives (before `onResume`), the start waits for the resume; the app
stopping first ends it. `failed` names why nothing started: `InvalidStateError` (no activity showing),
`AbortError` (the app stopped first), `NotFoundError` (no app handles the intent), `NotAllowedError` (a
`SecurityException`) or `UnknownError`. Without `failed`, such a start answers `RESULT_CANCELED`. It returns a
function that withdraws a start still waiting for the resume, answering neither, which a call let go
(`cancel(request)`) uses so that no sheet opens for it. `visible` says whether the activity shows, resumed or
paused under a dialog: Android lets such an app start an activity, as Credential Manager starts its sheet.
`whenResumed(failed, go)` runs `go` with the activity once it is resumed, waiting as a start does, for a
prompt the platform keeps only over the app's own top activity (`BiometricPrompt`); `failed` has
`InvalidStateError` or `AbortError`, and the function it returns withdraws the wait. `invoke(handle, handler,
args, reply)` runs an app handler on the host's owner thread and delivers its answer on the main thread. The
activity binds the roster's names as it is made (`Native.bindExtensions`). Outside the agent the host binds
them as in production; under it, those a drive names (`--bind`) as in production and the rest told they run
under the agent, which answer an interface that is its own substitute behind the runner's tickets; the
substitute answers every other. Android runs one session a process, which ends with the process:
`destroy(done)` is not called. `openURL("app-settings:")` opens the app's page in Settings
(`ACTION_APPLICATION_DETAILS_SETTINGS`), journaled only under the agent.
`packages/geolocation/android/Geolocation.kt` is one. `permission(name)` and `askPermission(name, done)` read
and ask a runtime permission with the one history every module shares: `denied` once a request was refused and
the platform owes no rationale after it (LLP 1133.008 D8 item 7; the camera's uses it, geolocation's and the
microphone's still keep their own). `tracks` is the session's track table: a package that opens an input adds
its tracks (`TrackEntry`, with `state` and, for a camera, `video`, the running capture), and one that consumes
a track subscribes (`TrackConsumer.live` for audio, `liveVideo` for a camera, whose `VideoSource` takes
CameraX use cases typed `Any`, so the reader links no CameraX).

A package can declare its own Kotlin point-of-interest service in its Android implementation's `exact.json`
(LLP 1133.030 D9). For example, `"manifest":
{"carAppService":{"name":"uz.voltai.car.VoltaiCarAppService","category":"POI","minCarApiLevel":1},"permissions":["androidx.car.app.MAP_TEMPLATES"]}`.
One bound package supplies the service. Its minimum is an integer from 1 through 8, the range of AndroidX Car
App 1.7.0 in the locked Maven graph. The build writes the template descriptor and both application metadata
entries. Omit the map permission for a screen that does not use map templates. The row omits AndroidX’s car
permission activity, notification receiver and connection query.

The public service class extends `dev.exact.car.PoiCarAppService` directly with an empty no-argument
constructor. Override `onCreateSession` and implement the screens in the returned AndroidX `Session`. Keep
other service methods private and initialize state in the session because Android creates the service before a
client authenticates. Exact checks the compiled class, supplies the final signature-aware validator and checks
each caller on the Binder thread. When a bind starts the process, the build admits Android's default
application, Exact's file provider and AndroidX's startup provider with the profile installer. Other providers
and initializers in that process fail the build. Android reserves `ALLOW_ALL_HOSTS_VALIDATOR` for development.
The package draws AndroidX templates in Kotlin independently of an Exact session. [Android host
validation](https://developer.android.com/reference/androidx/car/app/validation/HostValidator)

A package whose library needs an AndroidX `ComponentActivity` (for example to register an
`ActivityResultLauncher` before `STARTED` or host a bottom sheet) can declare an unexported package-private
host activity in its Android `exact.json` (LLP 1133.030 D9): `"manifest":
{"activities":[{"name":"com.example.pkg.SheetActivity","private":true}]}` (optional `"theme"`: `"translucent"`
for `@style/ExactTranslucent`, the default, or `"opaque"` for `@style/ExactLaunch`). The activity class must
live in the same Kotlin package as the implementation class. Because `:canvas` keeps `androidx.activity` as an
internal `implementation` dependency, a package that subclasses `ComponentActivity` directly also declares
`"maven": ["androidx.activity:activity:1.9.0"]` unless a library dependency already supplies it. The build
emits `<activity android:name="…" android:exported="false" android:theme="…" tools:node="replace" />` with no
intent filter, checks the merged manifest so no dependency widens it or targets it with an `<activity-alias>`
(including non-literal `targetActivity` references), and rejects external library overrides of any reserved
Exact theme selected by the app's private activities (`@style/ExactTranslucent` or `@style/ExactLaunch`).
`ExactActivity` stays a plain `Activity`; launch the private activity by explicit `Intent` through
`ExtensionContext.startActivityForResult`.

### Maven libraries: one locked, verified Gradle graph (LLP 1133.008 D8 item 5)

An implementation may name Maven coordinates on Google's Maven and Maven Central in its `exact.json`,
`"maven": ["androidx.camera:camera-camera2:1.6.2", …]` (`packages/camera`, `packages/media-capture`). An app
names libraries its own Kotlin in `modules/android` needs in `app.json`:

```json
{ "host": { "android": { "maven": ["org.apache.commons:commons-lang3:3.17.0"] } } }
```

Both arrays take `group:artifact:version` with a pinned version: no ranges, dynamic selectors, SNAPSHOTs,
classifiers or repository URLs. Neither adds a Gradle plugin. For coordinates published only on a vendor's
HTTPS Maven repository, an app (`host.android.mavenRepositories` in `app.json`) or a bound package
(`mavenRepositories` in `android/exact.json`) may declare group-scoped repositories (LLP 1133.001 D9, LLP
1030.003 D8):

```json
{ "host": { "android": {
  "maven": ["com.mapbox.maps:android-ndk27:11.36.0"],
  "mavenRepositories": [{ "url": "https://api.mapbox.com/downloads/v2/releases/maven", "groups": ["com.mapbox.*"] }]
} } }
```

Each entry requires an `https://` URL (without credentials, query, or fragment) and a non-empty `groups` list
of exact groups (`"com.mapbox.maps"`) or subgroup prefixes of at least two dot-separated segments
(`"com.mapbox.*"`), excluding reserved platform/host groups (`dev.exact`, `androidx`, `com.android`,
`com.google.android`, `org.jetbrains.kotlin`, `org.jetbrains.kotlinx`, `junit`, `org.robolectric`) and
overlapping prefixes across distinct URLs. Repositories are appended after `google()` and `mavenCentral()` in
`settings.gradle.kts` (`pluginManagement` untouched) with `mavenContent { releasesOnly() }` and Gradle
`content { includeGroup / includeGroupAndSubgroups }`. `--write-locks` prints the custom repositories it
resolves from, and every downloaded artifact stays pinned by `gradle.lockfile` and `gradle-verification.xml`.
A conflict between direct declarations of the same artifact is refused with both coordinates and their
declaration files named. They resolve in the app's one Gradle graph, with the reader's own AndroidX (Compose,
for an app with a date or time control), so a camera beside a date picker builds; two closures of AndroidX
would not. `agent-android.mjs` passes the union of the app's and bound implementations' coordinates
(`-Pmaven`) and scoped repositories (`-PmavenRepositories`), and the graph is held by Gradle's own means:

- Gradle locks each `:app` configuration to the app's `gradle.lockfile` in `STRICT` mode (`-PmavenLock`). It
  refuses a module missing from that configuration's lock. The canvas's dependencies reach `:app`
  transitively, so Gradle can keep an older locked version when the canvas raises its request. Exact resolves
  a copy of the classpath with locking disabled. If a dependency the shell modules declare directly resolves
  to a newer version there, the build stops and names the module, both versions and the lock-writing command.
  A higher lock is allowed. Gradle's usual rules apply to other transitive dependencies.
- **Verified:** Gradle's dependency verification (SHA-256 of every artifact and its metadata, plugins
  included), from the app's `gradle-verification.xml`. Gradle reads that file only from the reader's
  `gradle/`, so the build copies it to `gradle/verification-metadata.xml` for the run and takes it away after
  (ignored by Git), and passes `--dependency-verification=strict`. `gradle.properties` leaves verification off
  for every other build.
- **Written** once, and again when the app's or a module's coordinates or the reader's graph changes (adding a
  date picker brings Compose): in the repository directory, `bun scripts/agent-android.mjs build <app> --apk
  --write-locks` (Gradle's `--write-locks` and `--write-verification-metadata sha256`); the app keeps both
  files with its source. They are written in a Gradle user home of their own with nothing resolved in it, as a
  fresh machine's is: from a warm cache Gradle fetches fewer files than a fresh machine verifies (a BOM's
  `.module` beside its `.pom`), so checksums written there fail a fresh build. That home keeps the user home's
  `gradle.properties` and init scripts and links its wrapper distributions; the write downloads the graph
  once, without a daemon, and the home is removed after. AGP resolves `com.android.tools.build:aapt2` with
  only the running host's OS classifier (`linux`, `osx` or `windows`), and Gradle's
  `--write-verification-metadata` records only artifacts resolved during that run ([Verifying
  dependencies](https://docs.gradle.org/current/userguide/dependency_verification.html)). While writing
  verification metadata, `:app` resolves all three `aapt2` classifiers in detached, unlocked configurations so
  Gradle downloads, checks and writes every host's jar checksum (sorted by artifact name, with LF line
  endings) without adding `aapt2` to `gradle.lockfile`; locks written on Linux, macOS or Windows verify on all
  three. Without the two files, an app whose modules or own Kotlin name libraries is refused before Gradle
  runs. The refusal and `exact add` name the directory and command: `in <app dir>: bun exact.mjs android
  --write-locks` when the app has its own launcher, otherwise the repository directory and command above, with
  `EXACT_APP_DIR` set to the app's directory unless it is `apps/<app>`. A locked build that fails dependency
  locking or verification names this command; review the dependency change and both regenerated files before
  committing them. In an app with its own launcher and a `gradle.lockfile`, `bun exact.mjs lock` refreshes
  Cargo and Swift locks and reports Android drift through Gradle without building the app. The Android
  `--write-locks` command rewrites the Gradle lock and checksums.

An app with no Maven libraries resolves as before, unlocked and unverified. Maven builds and lock reports on
the same checkout take turns using Gradle's verification file. A library that is not on those repositories
stays LLP 1133.001 D9's pinned `artifacts`. `packages/camera/test/android.mjs` exercises locking and
verification in an app with CameraX and Compose.

