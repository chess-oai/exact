package dev.exact.canvas

import android.app.Activity
import android.content.Context
import android.graphics.Color
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.window.WindowSdkExtensions
import androidx.window.layout.WindowInfoTracker
import java.io.File

/**
 * What drives an app from outside the reader: a benchmark's scroll and tap driver, a test's. The reader has none of
 * its own and waits on none. An activity attaches one by overriding [ExactActivity.drive].
 */
fun interface Drive {
    /** The first frame after successful startup, even with an empty page: called once, on the main thread. */
    fun contentReady()
    fun windowEntered() {}
}

/**
 * One exact2 app on the Canvas host. Launch extras: `freeze=1` (BENCH_FREEZE), `start=N` (BENCH_START_INDEX),
 * `kinds=…` (BENCH_KINDS); `scenario` reaches the data source as BENCH_SCENARIO, `live` as BENCH_LIVE.
 */
open class ExactActivity : Activity() {
    /** The app's native modules (LLP 1024), by name. */
    protected open val modules: Map<String, NativeModule> = emptyMap()
    /** The `video` and `audio` elements' player ([VideoPlayer]), where the APK links one (LLP 1042.001 D2). */
    protected open val video: ((Context) -> VideoPlayer)? = null
    private var natives: Natives? = null
    internal val picture by lazy { VideoPictureInPicture(this) }
    internal fun floatPicture(target: MediaAllocation) {
        natives?.floatPicture(target, picture) ?: target.tell("pictureinpictureerror", "no video player is mounted", "")
    }
    // After system expansion the activity resumes. After Close it stops, sometimes before the mode callback.
    private var pictureAwaitingResume: MediaAllocation? = null
    internal fun leftPicture(target: MediaAllocation) {
        if (!nativeStarted) natives?.stopPicture(target)
        else if (!nativeResumed) pictureAwaitingResume = target
    }
    override fun onPictureInPictureModeChanged(active: Boolean, config: android.content.res.Configuration) {
        super.onPictureInPictureModeChanged(active, config)
        picture.modeChanged(active)
    }
    private val hostedModules by lazy { HostedModules(Extensions.withViews(modules)) }

    /** A signed update activated ([Requests]): the open videos and pages are opened from its assets again, and its
     * boot is good once the view draws it; a control's press waits for that frame too. */
    internal fun assetsMoved() {
        natives?.reroot()
        if (!::view.isInitialized) return
        drawn = false
        // A frame of the previous generation, already queued, no longer counts.
        stops++
        view.blessNext()
        val start = stops
        view.viewTreeObserver.registerFrameCommitCallback { if (start == stops) { drawn = true; Controls.ready(this) } }
    }
    internal var moduleOwners: ModuleOwners? = null
        private set
    private var retainedModules: Any? = null
    private var moduleState: Bundle? = null
    // Primitive lifecycle facts keep AndroidX off the path of apps without module or hatch views.
    private var modulePhase = 1
    internal fun prepareHostedView() {
        if (moduleOwners == null) {
            moduleOwners = ModuleOwners(root, moduleState, retainedModules, ::leave, ::commitBack, ::backProgress).also {
                it.subscribe()
                it.move(modulePhase)
                if (Build.VERSION.SDK_INT >= 33) {
                    it.onBackPressedDispatcher.setOnBackInvokedDispatcher(backCallback)
                    backCallback.take(it.onBackPressedDispatcher.hasEnabledCallbacks())
                }
            }
            requests.surfaces?.connectBack()
            moduleState = null
            retainedModules = null
        }
    }

    final override fun onRetainNonConfigurationInstance(): Any? = moduleOwners?.viewModelStore ?: retainedModules

    private var nativeState: Bundle? = null
    internal var nativeStarted = false
        private set
    internal var nativeResumed = false
        private set
    /** Whether this is Android's top resumed activity: another app's window, a permission prompt or the other side of
     * a split screen takes that, and this activity's own dialogs, pickers and menus do not. Main thread. */
    internal var topResumed = false
        private set
    /** The app's text fields, each the platform's own ([Fields], LLP 1115.001 D8). */
    private var fields: Fields? = null
    /** The row pitch `start=N` scrolls by (0: the app's plan scrolls to it itself). */
    protected open val startPitchDp = 0f
    /** The app has text fields: keys and the software keyboard reach it ([Keys]). */
    protected open val input = false
    /** What shows a date or time control's picker (LLP 1115.001.000 D1): the framework's dialogs, unless the app
     * links a library's (the shell's Compose Material 3 pickers, linked when the plan has such a control). */
    open val pickers: Pickers get() = FrameworkPickers

    /** The app's Kotlin hatches (LLP 1115.001.000 D4), made the first time exact2 tells a moment, which is after
     * first pixel; one for the process, as exact2's host is, and given each activity made again. */
    internal fun hatches(required: Boolean = false): HatchReader? {
        if (!hatchesLooked) { hatchesLooked = true; hatchReader = HatchReader.make(this) }
        if (required && hatchReader == null) hatchReader = HatchReader(this, object : ExactHatches() {})
        return hatchReader
    }

    /** Hosted field [node]'s `EditText`, where the reader hosts it now (main thread). */
    internal fun hostedField(node: Int): android.view.View? = fields?.text(node)
    /**
     * The seam a driver attaches at ([Drive]); the default attaches none. Called once, as the activity is made, when
     * the host has begun to boot and before the view is made: a driver sets the window up and reads its own launch
     * extras here. [scroll] moves the app's feed by a distance in pixels ([ExactView.scrollBy]) and may be called once
     * [onCreate] has returned.
     */
    protected open fun drive(scroll: (Float) -> Unit): Drive? = null
    private var driver: Drive? = null
    internal lateinit var view: ExactView
        private set
    /** The process's gamepads ([Pads]): every key and motion event is offered to them first. */
    private val pads: Pads get() = Pads.attach(this)

    override fun dispatchKeyEvent(event: android.view.KeyEvent): Boolean {
        hadSessionInput = true
        return pads.key(event, requests.padInput) || super.dispatchKeyEvent(event)
    }
    override fun dispatchGenericMotionEvent(event: android.view.MotionEvent): Boolean =
        pads.motion(event, requests.padInput) || super.dispatchGenericMotionEvent(event)
    override fun onEnterAnimationComplete() {
        super.onEnterAnimationComplete()
        driver?.windowEntered()
    }
    internal var windowTouch = false
        private set
    /** Every touch of the window, seen by a drag out of the app first ([DragOut.touched]). */
    override fun dispatchTouchEvent(event: android.view.MotionEvent): Boolean {
        hadSessionInput = true
        when (event.actionMasked) {
            android.view.MotionEvent.ACTION_DOWN -> windowTouch = true
            android.view.MotionEvent.ACTION_UP, android.view.MotionEvent.ACTION_CANCEL -> windowTouch = false
        }
        DragOut.touched(event)
        if (event.actionMasked == android.view.MotionEvent.ACTION_DOWN && ::root.isInitialized) {
            root.access.touched()
            requests.surfaces?.answers?.touched()
        }
        return if (::view.isInitialized) view.fingers.inWindow(event) { super.dispatchTouchEvent(event) }
        else super.dispatchTouchEvent(event)
    }

    override fun onCreate(state: Bundle?) {
        // An activity made again in a process whose host runs (LLP 1115.001 D15.1: a configuration change this
        // activity does not declare, or one the system destroyed in the background) starts no second host: its view
        // adopts the one that runs ([Owner.boot], [Native.start]). The environment below is read once, as the library
        // loads and the host boots, and other threads read it from then on, so it is written only the first time.
        val again = Exact.live
        // A host [Headless] booted has had no activity: this one's intent launches the app, as a new process's does.
        val launching = !again || Exact.unshown
        // A history launch carries no new callback, and a new process has no auth session to resume.
        if (launching || intent.flags and android.content.Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) intent.data?.takeIf { Auth.claims(this, it) }?.let { intent.data = null }
        Exact.live = true
        Exact.unshown = false
        take()
        super.onCreate(state)
        nativeState = state?.getBundle("exact.hosted")
        moduleState = state?.getBundle("exact.moduleOwners")
        // Activity releases its non-configuration instance on resume; module owners stay lazy beyond it.
        retainedModules = lastNonConfigurationInstance
        hatchReader?.activity = this
        // The starting window goes the moment the first frame is drawn, not after its exit fade (splashfade=1: the
        // platform's fade, to compare): the first frame is what shows.
        if (Build.VERSION.SDK_INT >= 31 && intent.getStringExtra("splashfade") != "1") Splash.quick(this)
        val arrived = Shares.arrived(intent, state != null)
        var envBytes: ByteArray? = null
        if (!again) {
            // Only with no HWUI shader cache: an install's first launch, or after the app's cache was cleared. HardwareRenderer
            // keeps it in the device-protected cache directory from Android 14, and in its code cache directory before. With
            // one, the warm-up cost the moto's launch ~9 ms and saved nothing. warmlaunch=0: the first screen makes its own GPU
            // pipelines, to compare.
            if (intent.getStringExtra("warmlaunch") != "0") {
                val device = createDeviceProtectedStorageContext()
                val shaders = if (Build.VERSION.SDK_INT >= 34) device.cacheDir else device.codeCacheDir
                val warmStamp = File(cacheDir, "exact-warm-ran")
                if (!File(shaders, "com.android.skia.shaders_cache").exists() && !warmStamp.exists()) {
                    try { warmStamp.createNewFile() } catch (_: Exception) {}
                    Warm.launch()
                }
            }
            environment(arrived)
            if (Setup.development && intent.getStringExtra("x_agent_seed_wait") == "1") {
                (drive {} as? AgentDrive)?.awaitSeed()
            }
            envBytes = Setup.environmentBytes()
            try { FilePicker.start(applicationContext) }
            catch (e: Exception) { android.util.Log.w("exact", "file picker: startup cleanup failed", e) }
        }
        edgeToEdge()
        // exact2's thread, made before the assets are checked: it loads exact2's library meanwhile.
        val hostOwner = owner()
        val appContext = applicationContext
        if (hostOwner != null) {
            hostOwner.tell {
                envBytes?.let(Native::environment)
                Native.trust(appContext)
                Native.assets(appContext.assets)
                if (envBytes != null) Exits.report(appContext)
            }
        } else {
            envBytes?.let(Native::environment)
            Native.trust(appContext)
            Native.assets(appContext.assets)
            if (envBytes != null) Exits.report(appContext)
        }
        // The modules' implementations the APK carries answer their names (LLP 1133.001 D5).
        Extensions.bind(this)
        Setup.assets(applicationContext)
        // What the host asks of the platform (LLP 1115.001 D5), acted on here, on the main thread.
        requests = Requests(this).also { it.back = ::takeBack }
        // No background of its own: the window's shows behind the page, the launch theme's surface until the host says
        // the page's ([chrome]).
        root = Root(this)
        // The top layer's windows (LLP 1115.001 D10) are this activity's, and outlive its reader.
        requests.surfaces = Surfaces(this, root).also { it.covering = { on -> fields?.covered(on) } }
        foldsOn = packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_SENSOR_HINGE_ANGLE)
        read()
        // The raw insets go to the host whenever they change, and the window's size when it does; nothing is padded
        // here (D3.3).
        root.setOnApplyWindowInsetsListener { _, insets -> window(insets); insets }
        root.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> window() }
        root.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) { keyboardGeometry?.onWindowAttached() }
            override fun onViewDetachedFromWindow(v: View) {
                keyboardGeometry?.onWindowDetached()
                if (Build.VERSION.SDK_INT == 30 && api30KeyboardProgress) sendKeyboardProgress(-1)
            }
        })
        syncKeyboardGeometryCallback()
        // A freeform or multi-window activity can move without laying out its children again
        val location = IntArray(2)
        root.viewTreeObserver.addOnPreDrawListener {
            if (!isInMultiWindowMode) return@addOnPreDrawListener true
            val x = location[0]
            val y = location[1]
            root.getLocationOnScreen(location)
            if (location[0] != x || location[1] != y) window()
            true
        }
        setContentView(root)
        applyCallLockScreen(CallsPush.ringing)
        accessibility.addAccessibilityStateChangeListener(accessWatch)
        // A restored share keeps its route; an auth callback can recreate a destroyed activity with saved state.
        if (!launching && (arrived || intent.data?.let { Auth.claims(this, it) } == true)) received(intent)
        else if (launching && arrived) {
            // The booted host read no launch location from the environment: it is given this intent's.
            if (again) Shares.request(this, intent)?.let { Exact.launchShare(it) } ?: launchUrl()?.let { Exact.launch(it) }
            // A notification's tap that started the app: held until the first frame ([Activations]); a control's
            // press until the app is ready in front ([Controls]).
            if (!CallsPush.receiveIntent(this, intent) && !Controls.receive(this, intent)) Activations.receive(this, intent)
        }
    }

    /** Show over the lock screen and turn the screen on only while an incoming call rings (LLP 1133.033 D11). */
    internal fun applyCallLockScreen(ringing: Boolean) {
        setShowWhenLocked(ringing)
        setTurnScreenOn(ringing)
    }

    /** The launching intent's URL (LLP 1133.023 D15 item 3): the activity is exported, so any app may start it with
     * one, which reaches only what the navigation root routes, as a link does. */
    private fun launchUrl(): String? =
        intent.data?.takeUnless { Shares.isShare(intent) || Auth.claims(this, it) }?.toString() ?: pushed(intent)

    /** A URL or a share given to the running activity: its location, as a link's (LLP 1133.023 D15 item 3), or the
     * share's (LLP 1133.024 D5; `singleTask` brings this task forward for it). */
    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        received(intent)
    }

    private fun received(intent: android.content.Intent) {
        if (CallsPush.receiveIntent(this, intent)) return
        if (Auth.receive(this, intent)) return
        if (Controls.receive(this, intent)) return
        if (Activations.receive(this, intent)) return
        if (Shares.isShare(intent)) Shares.request(this, intent)?.let { Exact.share(it) }
        else (intent.data?.toString() ?: pushed(intent))?.let { Exact.open(it) }
    }

    /** The location a push Firebase showed opens: `navigate` from the intent its tap starts, which carries the
     * message's `data` and Firebase's `google.message_id` (LLP 1133.004.000 D7). [PushLocation] also reads Expo's
     * `body.navigate`. The location has a link's trust, as any app could start the activity with a link. */
    private fun pushed(intent: android.content.Intent): String? =
        intent.takeIf { it.hasExtra("google.message_id") }?.let { PushLocation.of(it::getStringExtra) }

    /** Whether an accessibility service is on (LLP 1115.001 D13). The reader answers one through its root
     * ([Root], [Access]) and asks exact2 for the tree only while one is on: with none, exact2 is never asked and
     * builds nothing. */
    private val accessibility by lazy { getSystemService(android.view.accessibility.AccessibilityManager::class.java) }
    private val accessWatch = android.view.accessibility.AccessibilityManager.AccessibilityStateChangeListener { on -> accessible(on) }

    /** A driver asked for the accessibility tree (`tree --ax`, [AgentDrive]): the reader answers it as it answers
     * a service, from then on, whether or not one is on. */
    private var asked = false

    /** A driver's `tree --ax`, its first half: the reader asks exact2 for the tree, if it was not already. */
    internal fun axAsk() {
        asked = true
        if (!root.accessible) accessible(true)
    }

    /** A driver's `tree --ax`, once exact2 has answered: what Android has for the window that is in front, the open
     * surface's or the page's, as the driver's reply (LLP 1080.002; `scripts/agent-ax.mjs` has the form). Read from
     * each node's own [android.view.accessibility.AccessibilityNodeInfo] ([Access.ax]). */
    internal fun ax(limit: Int, scope: AxTargetScope? = null): org.json.JSONObject {
        val surface = requests.surfaces?.answers
        val hosted = if (surface != null) emptyList() else natives?.hostedForAx().orEmpty()
        return axReply(surface ?: root.access, limit, surface != null, hosted, { id -> hatchReader?.word(id) }, scope = scope)
    }

    /** Whether the tree [ax] reads is older than what exact2 last published: a stream the reader holds back for a
     * native view's copy ([Natives.prepare]) holds the statements of the tree and its fields that came with it. */
    internal fun axBehind(): Boolean = view.owner?.queue?.any { it.access != null || it.fields != null } == true

    /** The accessibility tree in front: the open surface's, or the page's. */
    internal val access: Access get() = requests.surfaces?.answers ?: root.access

    /** Whether the window has heard a drag start and not yet its end ([Root.dragging]). */
    internal val windowDragging: Boolean get() = ::root.isInitialized && root.dragging

    /** A service came on, or the last one went; or this activity's reader was made ([read]) and is told which. */
    private fun accessible(on: Boolean) {
        if (!reads() || !::view.isInitialized) return
        if (!on && asked) return
        if (on == root.accessible && !on) return
        root.accessible = on
        view.natives?.accessible(on)
        if (!on) { root.access.clear(); requests.surfaces?.access(null) }
        val owner = view.owner
        if (owner != null) owner.access(on) else view.accessible(on)
    }

    /** exact2's statement of the accessibility tree ([Native.access]): the page's goes to the root, a surface's to
     * that surface's window, and the page under an open surface then has nothing that can be reached. */
    private fun accessTold(words: IntArray) {
        val told = Access.Told(words)
        if (told.surface == 0) { requests.surfaces?.access(null); root.access.told(told) }
        else { root.access.clear(); requests.surfaces?.access(told) }
    }

    private lateinit var requests: Requests
    internal fun soundState() = requests.soundState()

    /** System Back goes where the app's routes send it ([Native.back], LLP 1115.001 D6). The callback is registered
     * only while the host says Back has somewhere to go in the app ([Requests.back]): at the first screen there is
     * none, so Back is the system's own, which leaves the app with its own animation. A Back that arrives and the
     * app does not take (it had somewhere to go a moment ago) finishes the activity, as it always did. */
    private val backCallback by lazy { Back(this) }
    private var takesBack = false
    private fun takeBack(on: Boolean) {
        moduleOwners?.let { it.subscribe(); return }
        if (on == takesBack) return
        takesBack = on
        if (Build.VERSION.SDK_INT >= 33) backCallback.take(on)
    }
    private fun commitBack(kind: Int, id: Int): Int {
        if (kind == 5 && requests.surfaces?.dismissBack(id) == true) return 1
        return Exact.back(kind, id).also {
            if (it == 1) view.refresh() else if (it == 0) finish()
        }
    }
    internal fun back() { commitBack(0, 0) }
    @Suppress("DEPRECATION")
    private fun leave() { if (Build.VERSION.SDK_INT < 33) super.onBackPressed() else finish() }
    /** Predictive Back's gesture as it goes ([Native.backProgress]): exact2 previews the pop or the sheet's close. */
    private fun backProgress(kind: Int, id: Int, phase: Int, progress: Float, edge: Int) {
        Exact.backProgress(kind, id, phase, progress, edge)
        view.refresh()
    }

    /** Before Android 13 Back arrives here, and the app's routes take it while they have somewhere to go. */
    @Deprecated("Android 13's OnBackInvokedDispatcher takes Back from then on ([Back]).")
    override fun onBackPressed() {
        if (Build.VERSION.SDK_INT < 33) {
            moduleOwners?.let { it.receiveBack(); return }
            if (takesBack) { back(); return }
        }
        @Suppress("DEPRECATION") super.onBackPressed()
    }

    /** [takeBack]'s callback from Android 13, in a class of its own: an older release never resolves its types. From
     * Android 14 it hears the gesture as it goes, so exact2 can preview what Back does (LLP 1115.001 D6, D12). */
    @android.annotation.TargetApi(33)
    private class Back(private val activity: ExactActivity) : android.window.OnBackInvokedDispatcher {
        private val root = activity.onBackInvokedDispatcher
        private var surface: android.window.OnBackInvokedDispatcher? = null
        private var hosted: android.window.OnBackInvokedCallback? = null
        private var registered = false
        private fun target(): android.window.OnBackInvokedCallback? {
            Exact.backHandoff?.flush()
            return hosted
        }
        private fun entry(current: () -> Boolean): android.window.OnBackInvokedCallback =
            if (Build.VERSION.SDK_INT >= 34) Predictive.callback(activity, ::target, current)
            else android.window.OnBackInvokedCallback {
                val handler = target()
                if (current()) handler?.onBackInvoked() ?: activity.back()
            }

        private val callback = entry { true }
        private var surfaceCallback: android.window.OnBackInvokedCallback? = null

        fun take(on: Boolean) {
            if (registered == on) return
            registered = on
            if (on) {
                root.registerOnBackInvokedCallback(android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback)
                surfaceCallback?.let { surface?.registerOnBackInvokedCallback(android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, it) }
            } else {
                root.unregisterOnBackInvokedCallback(callback)
                surfaceCallback?.let { surface?.unregisterOnBackInvokedCallback(it) }
            }
        }

        // A focusable window needs the same entry point. The activity keeps its place at default priority.
        fun surface(next: android.window.OnBackInvokedDispatcher?, current: () -> Boolean) {
            val window = next?.takeUnless { it === root }
            if (window === surface) return
            if (registered) surfaceCallback?.let { surface?.unregisterOnBackInvokedCallback(it) }
            surface = window
            surfaceCallback = window?.let { entry(current) }
            if (registered) surfaceCallback?.let { window?.registerOnBackInvokedCallback(android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, it) }
        }

        override fun registerOnBackInvokedCallback(priority: Int, callback: android.window.OnBackInvokedCallback) {
            hosted = callback
            take(true)
        }
        override fun unregisterOnBackInvokedCallback(callback: android.window.OnBackInvokedCallback) {
            take(false)
        }
    }

    @android.annotation.TargetApi(33)
    internal fun backSurface(window: android.window.OnBackInvokedDispatcher?, current: () -> Boolean = { false }) { backCallback.surface(window, current) }

    @android.annotation.TargetApi(34)
    private object Predictive {
        fun callback(activity: ExactActivity, target: () -> android.window.OnBackInvokedCallback?, current: () -> Boolean) =
            object : android.window.OnBackAnimationCallback {
                private var started = false
                private var handler: android.window.OnBackAnimationCallback? = null
                override fun onBackStarted(e: android.window.BackEvent) {
                    handler = target() as? android.window.OnBackAnimationCallback
                    started = current()
                    if (!started) { handler = null; return }
                    handler?.onBackStarted(e) ?: activity.backProgress(0, 0, 0, e.progress, e.swipeEdge)
                }
                override fun onBackProgressed(e: android.window.BackEvent) {
                    if (!started) return
                    if (!current()) { onBackCancelled(); return }
                    handler?.onBackProgressed(e) ?: activity.backProgress(0, 0, 1, e.progress, e.swipeEdge)
                }
                override fun onBackCancelled() {
                    if (!started) return
                    handler?.onBackCancelled() ?: activity.backProgress(0, 0, 2, 0f, 0)
                    started = false
                    handler = null
                }
                override fun onBackInvoked() {
                    val selected = if (started) handler else target()
                    if (!current()) { onBackCancelled(); return }
                    started = false
                    handler = null
                    selected?.onBackInvoked() ?: activity.back()
                }
            }
    }

    /** The starting window goes the moment the first frame is drawn (Android 12's SplashScreen), in an object of its
     * own: an older release never resolves its types. */
    @android.annotation.TargetApi(31)
    private object Splash {
        fun quick(activity: Activity) {
            StartingWindow.shown()
            activity.splashScreen.setOnExitAnimationListener { it.remove(); StartingWindow.removed() }
        }
    }

    /** Where exact2 keeps the app's files, and APK assets that need a file path are extracted on demand: the app's
     * own files directory, which the system keeps encrypted until the phone is first unlocked, as any app's is. */
    private val storage: File by lazy { filesDir }
    /** A driver was asked for, once ([drive]), and told of the first content once, whatever view draws it again. */
    private var driven = false
    private var ready = false

    /** exact2's own thread ([Owner]), the process's one: its thread holds the host, which a reader made again adopts.
     * Null with owner=0: exact2 on the main thread (booting on its own thread first unless asyncboot=0), to compare. */
    private fun owner(): Owner? {
        // The process's host runs on it, whatever this launch's extras say.
        Exact.owner?.let { return it }
        if (intent.getStringExtra("owner") == "0") return null
        // exactprio=display: exact2's thread above the main thread (THREAD_PRIORITY_DISPLAY), to compare.
        val priority = if (intent.getStringExtra("exactprio") == "display") android.os.Process.THREAD_PRIORITY_DISPLAY
            else android.os.Process.THREAD_PRIORITY_DEFAULT
        return Owner(intent.getStringExtra("hwbuf") != "0", intent.getStringExtra("fast") != "0", priority, intent::getStringExtra).also { Exact.owner = it }
    }

    /**
     * Make this activity's reader, the view that replays the host's streams with the hosted views under it, and give
     * it the host: booted now, or adopted where one runs already ([Native.start]). Called when the activity is made,
     * and again each time it starts after a stop (LLP 1115.001 D15.2): Android discards a stopped window's display
     * lists, the rows and pictures the reader kept among them, so the reader that comes back holds nothing the host
     * sent it. A new one adopts the host, which paints everything again for it; the app is as it was.
     */
    private fun read() {
        val elements = Natives(this, { AssetRoot.of(this) }, hostedModules, video)
        val oldChildren = root.childCount
        root.addView(elements, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        natives?.let { old ->
            elements.takeModuleViews(old)
            old.destroyAll(keepPlayback = true)
        }
        fields?.leaving()
        root.removeViews(0, oldChildren)
        // Before the host boots: its first layout measures the app's text fields in a field of this activity's
        // theme ([Fields.measure], LLP 1115.001 D8).
        Fields.context = this
        val owner = owner()?.also { it.published = { view.onPublished() } }
        // The device's settings, told before the host boots: its first frame is laid out and painted with them. Its
        // colours too (D4): read again by each reader, since a wallpaper changed while the last one was stopped is
        // another palette.
        PointerWatch.start(this)
        val device = Device.read(this)
        val finePointer = Device.reportsFinePointer(this, device.tv)
        val colors = Palette.read(this).also { toldColors = it }
        // The window as it is now, with the system's raw insets (D3.3): told before the host boots too, so the page is
        // laid out where it will be shown. The view's own size is never told: the presenter places the page.
        val placement = foldWindow()
        val size = placement.bounds.width() to placement.bounds.height()
        val density = Device.scale(this)
        val edges = geometry(root.rootWindowInsets, placement)
        toldWindow = Triple(size, density, edges.toList())
        // asyncboot=0: boot when the view is laid out, on the main thread, to compare. Otherwise now, on a thread of
        // its own: exact2 boots and paints its first frame while Android sets the activity up, and the view takes it
        // when it is laid out.
        var booting = false
        lateinit var reader: ExactView
        val live = intent.getStringExtra("live").let { it == "1" || it == "true" }
        if (owner != null) {
            owner.chrome = { c -> chrome(c) }
            owner.asked = requests::perform
            owner.rates = { r -> natives?.frameRates(r) }
            owner.displays(this)
            frameIdentity(owner)
            owner.configure(device, finePointer)
            owner.colors(colors)
            owner.window(size.first, size.second, density, edges)
            booting = owner.boot(size.first, size.second, density, storage.absolutePath, noBackupFilesDir.absolutePath, live) { ok -> reader.ownerStarted(ok) }
        } else {
            // Publish the initial snapshot before starting `exact-load`, so a later `PointerWatch` callback on the
            // main looper cannot be overwritten by it.
            device.tell(finePointer); Native.colors(colors); Native.window(size.first, size.second, density, edges)
            if (intent.getStringExtra("asyncboot") != "0") {
                try { Native.hardwarePictures(intent.getStringExtra("hwbuf") != "0") } catch (e: UnsatisfiedLinkError) { }
                Thread({
                    Native.startAsync(size.first, size.second, density, storage.absolutePath, noBackupFilesDir.absolutePath, live)
                }, "exact-load").apply { priority = Thread.MAX_PRIORITY }.start()
                booting = true
            }
        }
        if (!driven) { driven = true; driver = drive { dy -> view.scrollBy(dy) } }
        val start = stops
        reader = ExactView(this, live) {
            if (start == stops) { drawn = true; Controls.ready(this) }
            if (!ready) {
                ready = true
                // `start=N` for an app whose rows have one pitch: scrolled there before the driver starts.
                val start = intent.getStringExtra("start")?.toIntOrNull() ?: 0
                if (start > 0 && startPitchDp > 0f) view.scrollBy(start * startPitchDp * Device.scale(this))
                driver?.contentReady()
                HttpNetworkWatch.start(applicationContext)
                Extensions.firstFrame()
                Activations.started()
                channelLocales = resources.configuration.locales
                Channels.made(this)
            }
        }
        view = reader
        view.booting = booting
        view.window = size
        view.chrome = { c -> chrome(c) }
        view.asked = { r -> requests.perform(r) }
        view.owner = owner
        view.hover.panes = { icon -> requests.surfaces?.pointerIcon(icon); view.bars?.pointerIcon(icon) }
        owner?.pointerIcon = view.hover::show
        requests.view = view
        Exact.answered = { view.onPublished() }
        Exact.turned = { pumpReader() }
        if (input) view.keys = Keys(view)
        natives = elements
        nativeState?.let { elements.lifecycle.restore(it) }
        nativeState = null
        if (nativeStarted) elements.lifecycle.event(ViewLifecycle.START)
        if (nativeResumed) elements.lifecycle.event(ViewLifecycle.RESUME)
        if (HatchReader.appType != null) elements.hatched = { node, context -> hatchReader?.made(node, context) }
        view.natives = elements
        elements.reader = view
        // The app's text fields (LLP 1115.001 D8) outlive a reader made again: a field keeps its view, and with it
        // its selection and its undo, while its node lives. Under the view, which takes every touch and hands a
        // field its own ([Fields.touch]).
        val hosted = fields ?: Fields(this).also { fields = it }
        hosted.adopted(view)
        // A surface of the top layer that is open over this reader's page keeps its fields from the focus.
        hosted.covered(requests.surfaces?.open == true)
        view.fields = hosted
        // What the reader answers accessibility services with (D13): the root answers for the page, the bars and
        // the fields; the page's view and the layers are pictures and say nothing themselves. A hosted web view
        // reports itself after exact2's nodes; a media controller stands at its node, as a field does.
        view.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        view.access = { words -> accessTold(words) }
        root.access.fields = hosted
        root.access.others = { listOfNotNull(elements.takeIf { it.childCount > 0 }, loopNotice?.label?.takeIf { it.isShown }) }
        root.access.controller = { elements.controller(it) }
        root.access.webView = { elements.webView(it) }
        root.addView(hosted, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        root.addView(view, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        root.drags.page = view
        val ticker = if (intent.getStringExtra("tag") == "1") TagView(this) { view.tagState() } else View(this)
        elements.frame = { ticker.invalidate() }
        hosted.frame = { ticker.invalidate() }
        if (ticker is TagView) {
            val d = resources.displayMetrics.density
            root.addView(ticker, FrameLayout.LayoutParams((12 * TagView.BIT_DP * d).toInt(), (TagView.BIT_DP * d).toInt()).apply {
                leftMargin = (TagView.X_DP * d).toInt(); topMargin = (TagView.Y_DP * d).toInt()
            })
        } else root.addView(ticker, FrameLayout.LayoutParams(1, 1))
        view.ticker = ticker
        // The app's bars (LLP 1115.001 D11), over the page and everything it hosts. The host tells this reader its
        // bars anew, as it paints everything again for it.
        requests.surfaces?.picture = view::picture
        view.bars = Bars(this, root, view::picture)
        loopNotice = android.system.Os.getenv("EXACT_DEV_PLAN")?.let { DevLoop.Notice(this, root, it) }
        accessible(accessibility.isEnabled || asked)
    }

    private var loopNotice: DevLoop.Notice? = null

    private var hostWantsKeyboardResting = false
    private var bootChromeSeen = false
    private var hadSessionInput = false
    private var keyboardGeometry: KeyboardGeometryTracker? = null
    private var api30KeyboardProgress = false

    internal fun keyboardGeometryDragStart() {
        keyboardGeometry?.onControlledDragStart()
    }

    internal fun keyboardGeometryDragEnd() {
        keyboardGeometry?.onControlledDragEnd()
    }

    private fun sendKeyboardProgress(depth: Int) {
        if (stopped || !reads()) return
        view.owner?.keyboardProgress(depth) ?: Native.keyboardProgress(depth)
    }

    /** Install the keyboard's progress callback while something follows the keys, and remove it when nothing does: on
     * API 31+ the `WindowInsetsAnimation.Callback` (LLP 1039 D11) while the app hears `keyboardgeometrychange`, a drive
     * runs, or the host's chrome asks for the keyboard's resting samples, as every owner does (LLP 1123 D7); on API 30
     * [KeyboardProgress] on the same condition. */
    private fun syncKeyboardGeometryCallback() {
        if (Build.VERSION.SDK_INT < 30 || !::root.isInitialized) return
        val want = hostWantsKeyboardResting || agentCarried() || driver is AgentDrive
        if (Build.VERSION.SDK_INT == 30) {
            if (want == api30KeyboardProgress) return
            api30KeyboardProgress = want
            root.setWindowInsetsAnimationCallback(if (want) KeyboardProgress(::sendKeyboardProgress) else null)
            if (!want) sendKeyboardProgress(-1)
            return
        }
        val tracker = keyboardGeometry ?: KeyboardGeometryTracker(
            onMotion = { windowToken, generation, unknown ->
                if (!stopped && reads()) {
                    view.owner?.keyboardMotion(windowToken, generation, unknown)
                        ?: try { Native.keyboardMotion(windowToken, generation, unknown) } catch (_: UnsatisfiedLinkError) {}
                }
            },
            onRestingSample = { windowToken, generation, imeBottomPx, seedSilent ->
                if (!stopped && reads()) {
                    view.owner?.keyboardResting(windowToken, generation, imeBottomPx, seedSilent)
                        ?: try { Native.keyboardResting(windowToken, generation, imeBottomPx, seedSilent) } catch (_: UnsatisfiedLinkError) {}
                }
            },
            onProgressDepth = { depth ->
                if (!stopped && reads()) {
                    view.owner?.keyboardProgress(depth) ?: Native.keyboardProgress(depth)
                }
            },
            readCurrentImeBottomPx = {
                if (!root.isAttachedToWindow) null
                else root.rootWindowInsets?.getInsets(android.view.WindowInsets.Type.ime())?.bottom
            },
        ).also {
            keyboardGeometry = it
            if (root.isAttachedToWindow) it.onWindowAttached()
        }
        val lateInstall = bootChromeSeen || hadSessionInput
        if (tracker.setInstalled(want, lateInstall)) {
            root.setWindowInsetsAnimationCallback(if (want) KeyboardGeometryCallback(tracker) else null)
        }
    }
    private lateinit var root: Root

    /** The app is edge to edge (LLP 1115.001 D3.4): the window reaches under transparent system bars and into the
     * display's cutout, and the software keyboard is an inset the host is told, not a pan of the window. Android 15
     * does most of this to every app that targets it; the calls make it so from Android 11 on, [Legacy] before. */
    @Suppress("DEPRECATION")
    private fun edgeToEdge() {
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false)
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode = android.view.WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            }
        } else Legacy.edgeToEdge(window)
        window.statusBarColor = Color.TRANSPARENT
        window.navigationBarColor = Color.TRANSPARENT
        window.isStatusBarContrastEnforced = false
        window.isNavigationBarContrastEnforced = false
        window.setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
    }

    /** The system's raw insets as the host takes them ([Native.window]): top, right, bottom, left for the system
     * bars, the display cutout, the software keyboard and the system's gestures, in pixels. */
    private fun edges(insets: android.view.WindowInsets): IntArray {
        val out = IntArray(16)
        if (Build.VERSION.SDK_INT < 30) { Legacy.edges(root.rootWindowInsets ?: insets, out); return out }
        val kinds = intArrayOf(
            android.view.WindowInsets.Type.systemBars(), android.view.WindowInsets.Type.displayCutout(),
            android.view.WindowInsets.Type.ime(), android.view.WindowInsets.Type.systemGestures(),
        )
        for ((k, kind) in kinds.withIndex()) {
            val i = insets.getInsets(kind)
            out[k * 4] = i.top; out[k * 4 + 1] = i.right; out[k * 4 + 2] = i.bottom; out[k * 4 + 3] = i.left
        }
        return out
    }

    private val foldTracker by lazy { WindowInfoTracker.getOrCreate(this) }
    private val hasHinge by lazy {
        packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_SENSOR_HINGE_ANGLE) || try {
            WindowSdkExtensions.getInstance().extensionVersion >= 6 && foldTracker.supportedPostures.isNotEmpty()
        } catch (_: UnsupportedOperationException) { false }
    }
    /** Whether the folds' updates are subscribed to. That takes milliseconds, so a device that declares no hinge
     * subscribes after its first frame, which still has the fold as it is then. */
    private var foldsOn = false
    /** Made and not yet resumed: what [configure] reads, [read] read moments ago. */
    private var fresh = true
    private val folds by lazy {
        val snapshot = if (WindowSdkExtensions.getInstance().extensionVersion >= 9)
            ({ foldTracker.getCurrentWindowLayoutInfo(this) }) else null
        WindowFolds(foldTracker.windowLayoutInfo(this), snapshot, ::foldWindow) { window() }
    }

    private fun geometry(insets: android.view.WindowInsets?, placement: FoldWindow): IntArray {
        val current = insets ?: if (Build.VERSION.SDK_INT >= 30) windowManager.currentWindowMetrics.windowInsets else null
        // Before API 30 a layout can arrive between inset dispatches, with no metrics fallback.
        val edges = current?.let(::edges) ?: toldWindow?.third?.take(16)?.toIntArray() ?: IntArray(16)
        if (!foldsOn) return edges
        val fold = folds.report(placement, hasHinge) ?: return edges
        return edges + fold
    }

    private fun foldWindow(): FoldWindow {
        val display = if (Build.VERSION.SDK_INT >= 30) this.display else Legacy.display(this)
        return FoldWindow(windowBounds(), display?.displayId ?: 0, display?.rotation ?: 0)
    }

    private fun windowBounds(): Rect {
        if (Build.VERSION.SDK_INT >= 30) return windowManager.currentWindowMetrics.bounds
        if (root.width == 0 || root.height == 0) {
            val (width, height) = Legacy.windowSize(this)
            return Rect(0, 0, width, height)
        }
        val location = IntArray(2)
        root.getLocationOnScreen(location)
        return Rect(location[0], location[1], location[0] + root.width, location[1] + root.height)
    }

    /** The window's size, density and insets as the host was last told them. */
    private var toldWindow: Triple<Pair<Int, Int>, Float, List<Int>>? = null

    /** Tell the host the window, whole, when its size, the display's density or any inset is not what it was last
     * told (LLP 1115.001 D3.3). The host answers with where the page is ([chrome]). */
    private fun window(insets: android.view.WindowInsets? = root.rootWindowInsets) {
        if (stopped || !reads()) return
        val placement = foldWindow()
        val size = if (root.width > 0 && root.height > 0) root.width to root.height
            else placement.bounds.width() to placement.bounds.height()
        val density = Device.scale(this)
        val edges = geometry(insets, placement)
        val imeBottom = edges[10]
        if (imeBottom > 0) hadSessionInput = true
        loopNotice?.place(maxOf(edges[0], edges[4]), maxOf(edges[1], edges[5]))
        val now = Triple(size, density, edges.toList())
        if (now != toldWindow) {
            toldWindow = now
            view.deviceScale = density
            val owner = view.owner
            if (owner != null) owner.window(size.first, size.second, density, edges)
            else { Native.window(size.first, size.second, density, edges); view.refresh() }
        }
        keyboardGeometry?.onWindowInsetsApplied(imeBottom)
    }

    /** What the host says to draw around the page ([Native.chrome]): the page's place in the window (x, y, width and
     * height in pixels), where the view and the hosted views under it are put; the colour behind the page and in the
     * edges it keeps out of, which is the window's background; the two bars' icon appearances; and whether the bars
     * give way to the page (LLP 1105 D7). */
    private fun chrome(c: IntArray) {
        loopNotice?.show((c[5] ushr 3) and 0x7)
        val wantResting = (c[5] and (1 shl 6)) != 0
        if (wantResting != hostWantsKeyboardResting || !bootChromeSeen) {
            hostWantsKeyboardResting = wantResting
            syncKeyboardGeometryCallback()
            bootChromeSeen = true
        }
        val g = android.view.Gravity.TOP or android.view.Gravity.LEFT
        for (child in listOfNotNull<View>(view, natives ?: return, fields)) {
            val lp = child.layoutParams as? FrameLayout.LayoutParams
            if (lp == null || lp.width != c[2] || lp.height != c[3] || lp.leftMargin != c[0] || lp.topMargin != c[1] || lp.gravity != g) {
                child.layoutParams = FrameLayout.LayoutParams(c[2], c[3]).apply {
                    gravity = g
                    leftMargin = c[0]; topMargin = c[1]
                }
            }
        }
        if (lastChromeBg != c[4]) {
            lastChromeBg = c[4]
            window.setBackgroundDrawable(android.graphics.drawable.ColorDrawable(c[4]))
        }
        val next = barAppearance(c[5])
        if (next != bars) {
            val hide = next.hidden.takeIf { it != bars?.hidden }
            bars = next
            applyBarAppearance(window, next, hide)
            requests.surfaces?.barAppearance(next)
        }
    }

    private var lastChromeBg: Int? = null

    /** The page's last resolved bar appearance from [chrome]; null before the first chrome update. */
    internal var bars: BarAppearance? = null
        private set

    private val displayChanges = object : android.hardware.display.DisplayManager.DisplayListener {
        override fun onDisplayAdded(id: Int) {}
        override fun onDisplayRemoved(id: Int) {}
        override fun onDisplayChanged(id: Int) {
            @Suppress("DEPRECATION")
            if (id == windowManager.defaultDisplay.displayId && Device.orientation(this@ExactActivity) != PointerWatch.currentDevice()?.orientation) configure()
        }
    }
    private fun pumpReader() { if (::view.isInitialized && view.started) view.pump() }
    internal fun refreshView() { if (::view.isInitialized) view.refresh() }
    private var stopContrastUpdates: (() -> Unit)? = null
    private var stopDurationScaleUpdates: (() -> Unit)? = null
    private val screenReaderChanged = android.view.accessibility.AccessibilityManager.TouchExplorationStateChangeListener { configure() }

    /** The device's colours as the host was last told them ([Palette]). */
    private var toldColors: IntArray? = null

    /** Read the device's settings and its colours and tell the host each, whole, when any of it is not what it was
     * last told (LLP 1115.001 D3.1, D4). */
    private fun configure() {
        if (!reads()) return
        val owner = view.owner
        val now = Device.read(this)
        if (!PointerWatch.isCurrent(now)) {
            val pointer = Device.reportsFinePointer(this, now.tv)
            if (owner != null) owner.configure(now, pointer)
            else { now.tell(pointer); if (stopped) Exact.mainThreadTurned() else view.refresh() }
        }
        val colors = Palette.read(this)
        if (!colors.contentEquals(toldColors)) {
            toldColors = colors
            if (owner != null) owner.colors(colors) else { Native.colors(colors); view.refresh() }
        }
    }

    /** The two settings the app is told that are no part of a [android.content.res.Configuration]: "remove
     * animations" and the 12 or 24-hour clock. Watched while the activity is started; read again when it starts. */
    private val settings = object : android.database.ContentObserver(android.os.Handler(android.os.Looper.getMainLooper())) {
        override fun onChange(selfChange: Boolean) = configure()
    }

    /** The locales the notification channels were last named in. */
    private var channelLocales: android.os.LocaleList? = null

    /** A configuration changed in place (LLP 1115.001 D15.1): the manifest declares the size, night mode, font scale,
     * bold text, locale, density and keyboard changes, so none of them makes the activity again. The settings go to
     * the host whole ([configure]), and the window with its density ([window]); a new size or new insets arrive
     * through the root's own listeners as well. */
    override fun onConfigurationChanged(config: android.content.res.Configuration) {
        super.onConfigurationChanged(config)
        configure()
        // The channels' names are the strings tables' (LLP 1133.004.000 D1).
        if (config.locales != channelLocales) { channelLocales = config.locales; Channels.made(this) }
        window()
    }

    /** The activity was stopped since its reader was made: Android discarded what that reader kept. */
    private var stopped = false
    /** This start's reader has drawn a frame; one of an earlier start or generation, which [stops] tells apart, does
     * not count. */
    private var drawn = false
    private var stops = 0

    /** In front, with a frame drawn since it last started: where a control's press that opened the app runs. */
    internal fun resumedAndDrawn() = nativeResumed && drawn

    /** The host does its frame work only while the activity is started (LLP 1115.001 D15.2), and a start after a
     * stop makes the reader again ([read]). */
    override fun onStart() {
        super.onStart()
        nativeStarted = true
        modulePhase = 2; moduleOwners?.move(modulePhase)
        if (stopped) { stopped = false; take(); read() }
        if (Build.VERSION.SDK_INT >= 34) {
            getSystemService(android.app.UiModeManager::class.java)?.let { mode ->
                val listener = android.app.UiModeManager.ContrastChangeListener { configure() }
                mode.addContrastChangeListener(mainExecutor, listener)
                stopContrastUpdates = { mode.removeContrastChangeListener(listener) }
            }
        }
        // Outline text ([Device.read]) has its own listener.
        if (Build.VERSION.SDK_INT >= 36) getSystemService(android.view.accessibility.AccessibilityManager::class.java)?.let { a ->
            val outline = android.view.accessibility.AccessibilityManager.HighContrastTextStateChangeListener { configure() }
            a.addHighContrastTextStateChangeListener(mainExecutor, outline)
            val ui = stopContrastUpdates
            stopContrastUpdates = { ui?.invoke(); a.removeHighContrastTextStateChangeListener(outline) }
        }
        if (Build.VERSION.SDK_INT >= 33) {
            val scaleListener = android.animation.ValueAnimator.DurationScaleChangeListener {
                if (android.os.Looper.myLooper() == android.os.Looper.getMainLooper()) configure()
                else root.post { if (nativeStarted) configure() }
            }
            android.animation.ValueAnimator.registerDurationScaleChangeListener(scaleListener)
            stopDurationScaleUpdates = { android.animation.ValueAnimator.unregisterDurationScaleChangeListener(scaleListener) }
        }
        contentResolver.registerContentObserver(android.provider.Settings.Global.getUriFor(android.provider.Settings.Global.ANIMATOR_DURATION_SCALE), false, settings)
        contentResolver.registerContentObserver(android.provider.Settings.System.getUriFor(android.provider.Settings.System.TIME_12_24), false, settings)
        getSystemService(android.hardware.display.DisplayManager::class.java)?.registerDisplayListener(displayChanges, null)
        getSystemService(android.view.accessibility.AccessibilityManager::class.java)?.addTouchExplorationStateChangeListener(screenReaderChanged)
        // What changed while the activity was stopped and is no configuration change. Made just now, read() told it,
        // and the folds start: both after the first traversal (a message behind it), with the window read again for
        // a fold that changed by then. Where only the subscription tells the fold, it starts now.
        // Defer WindowInfoTracker initialization past the first frame on devices without a hinge sensor.
        if (fresh && !foldsOn) root.post { if (nativeStarted) { foldsOn = true; folds.start(); configure(); window() } }
        else { foldsOn = true; folds.start(); configure() }
        natives?.lifecycle?.event(ViewLifecycle.START)
        Extensions.started()
        // Retire stale HTTP pools and unhide before `view.running(true)` pumps the first resumed frame.
        Exact.hidden(false)
        view.running(true)
        requests.foreground(true)
        if (measured) Exact.owner?.windowFrames?.attach(window)
        applyCallLockScreen(CallsPush.ringing)
    }

    /** A driver's launch: the window's frames are measured for `perf frames` while it shows (LLP 1079.000 §6.2). */
    private val measured by lazy { agentCarried() }

    /** The device a `perf frames report` names. */
    private fun frameIdentity(owner: Owner) {
        if (!measured) return
        val display = (getSystemService(android.hardware.display.DisplayManager::class.java))?.getDisplay(android.view.Display.DEFAULT_DISPLAY)
        val identity = org.json.JSONObject().put("host", "android").put("app", packageName.take(160))
            .put("device", "${Build.MANUFACTURER} ${Build.MODEL}".take(160))
            .put("os", "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})")
            .put("emulator", Build.FINGERPRINT.contains("generic") || Build.HARDWARE.contains("ranchu"))
            .put("displayMaximumHz", display?.supportedModes?.maxOfOrNull { it.refreshRate } ?: 0f)
        owner.tell { try { Native.frameIdentity(identity.toString().toByteArray()) } catch (e: UnsatisfiedLinkError) {} }
    }

    override fun onTopResumedActivityChanged(isTopResumedActivity: Boolean) {
        super.onTopResumedActivityChanged(isTopResumedActivity)
        topResumed = isTopResumedActivity
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (reads()) Extensions.windowFocusChanged(hasFocus)
        if (!hasFocus && reads()) pads.background()
        if (hasFocus) {
            Activities.resumed()
            picture.pageReady()
        }
        // Over the keyguard's dismissal: focus comes once the phone is unlocked.
        if (hasFocus) Controls.ready(this)
    }

    override fun onStop() {
        stopped = true
        drawn = false
        stops++
        Controls.stopped(this)
        Exact.owner?.windowFrames?.detach(window)
        nativeStarted = false
        modulePhase = 1; moduleOwners?.move(modulePhase)
        requests.foreground(false)
        if (reads()) Auth.stopped(isInMultiWindowMode)
        // A replaced activity's stop can come after its successor's start: the page is the successor's to hide.
        if (reads()) Exact.hidden(true)
        if (reads()) pads.background()
        if (reads()) Extensions.stopped(isChangingConfigurations)
        view.running(false, reads())
        natives?.lifecycle?.event(ViewLifecycle.STOP)
        pictureAwaitingResume?.let { natives?.stopPicture(it) }
        pictureAwaitingResume = null
        natives?.stopMedia(allowBackground = !isFinishing && reads())
        // Behind the hide, the pads' release and the stop of the turns (none queued after it), what they and anything
        // since the pause committed is on disk before Android may kill it.
        if (!Exact.drainStore()) android.util.Log.w("exact", "the store's writes did not finish before the stop")
        Partitions.flush(natives?.profiles().orEmpty())
        if (reads() && !isChangingConfigurations) updateWidgets()
        stopContrastUpdates?.invoke()
        stopContrastUpdates = null
        stopDurationScaleUpdates?.invoke()
        stopDurationScaleUpdates = null
        contentResolver.unregisterContentObserver(settings)
        getSystemService(android.hardware.display.DisplayManager::class.java)?.unregisterDisplayListener(displayChanges)
        getSystemService(android.view.accessibility.AccessibilityManager::class.java)?.removeTouchExplorationStateChangeListener(screenReaderChanged)
        super.onStop()
    }

    /** Ask the app's own home-screen widgets to refresh, now that what it wrote is on disk (LLP 1126.003 D5): an
     * explicit request to each placed provider of this package, by name, so the reader links nothing of the widgets
     * module. Its action (the widgets' `Provider.ACTION_APP_REFRESH`) drops a kept timeline when the store revision
     * moved, so a sign-out whose refresh then fails shows no account while an unchanged offline visit keeps its copy. */
    private fun updateWidgets() {
        if (Build.VERSION.SDK_INT < 31) return
        val manager = getSystemService(android.appwidget.AppWidgetManager::class.java) ?: return
        for (info in manager.getInstalledProvidersForPackage(packageName, null)) {
            if (manager.getAppWidgetIds(info.provider).isEmpty()) continue
            sendBroadcast(android.content.Intent("dev.exact.widgets.APP_REFRESH").setComponent(info.provider))
        }
    }

    /** In front again: a share sheet that was up and chose nothing was dismissed ([Requests.resumed]); an extension
     * reads again what the person may have changed in Settings ([Extensions.resumed]). */
    override fun onResume() {
        super.onResume()
        window()
        if (fresh) fresh = false else configure()
        nativeResumed = true
        pictureAwaitingResume = null
        picture.pageReady()
        modulePhase = 3; moduleOwners?.move(modulePhase)
        natives?.lifecycle?.event(ViewLifecycle.RESUME)
        Auth.resumed(isInMultiWindowMode)
        requests.resumed()
        Extensions.resumed()
        CallsPush.onActivityResumed(applicationContext)
        Activities.resumed()
        Controls.ready(this)
    }

    override fun onPause() {
        nativeResumed = false
        modulePhase = 2; moduleOwners?.move(modulePhase)
        natives?.lifecycle?.event(ViewLifecycle.PAUSE)
        // Everything committed before the pause is on disk (exact2 writes the store on a thread of its own).
        if (!Exact.drainStore()) android.util.Log.w("exact", "the store's writes did not finish before the pause")
        Extensions.paused()
        requests.paused()
        super.onPause()
    }

    /** A permission an extension asked for ([ExtensionContext.requestPermissions], LLP 1133.002 D9). */
    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        Extensions.permissionsResult(requestCode, permissions, grantResults)
    }

    /** An activity an extension started for its result ([ExtensionContext.startActivityForResult], LLP 1133.018 D13
     * item 2). */
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: android.content.Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (Auth.result(this, requestCode, resultCode, data)) return
        Extensions.activityResult(requestCode, resultCode, data)
    }

    override fun onSaveInstanceState(state: Bundle) {
        modulePhase = 1
        (moduleOwners?.save() ?: moduleState)?.let { state.putBundle("exact.moduleOwners", it) }
        natives?.lifecycle?.save()?.let { state.putBundle("exact.hosted", it) }
        super.onSaveInstanceState(state)
    }

    @Deprecated("Deprecated in Android")
    override fun onLowMemory() {
        natives?.lifecycle?.event(ViewLifecycle.LOW_MEMORY)
        super.onLowMemory()
    }

    override fun onDestroy() {
        picture.destroy()
        if (foldsOn) folds.stop()
        accessibility.removeAccessibilityStateChangeListener(accessWatch)
        requests.destroy()
        release()
        if (Build.VERSION.SDK_INT >= 33 && moduleOwners != null) backCallback.take(false)
        moduleOwners?.destroy(isChangingConfigurations)
        // A recreated activity can finish before mounting its first module view.
        if (moduleOwners == null && !isChangingConfigurations) retainedModules?.let { ModuleOwners.clear(it) }
        super.onDestroy()
    }

    /** This activity's view reads the host from now on. One that read it before and is not destroyed yet (it
     * finished: its stop and onDestroy come after this activity's create or start) lets go of the host now, before
     * this one's view takes it, and from then on tells the host nothing. */
    private fun take() {
        if (reads()) return
        Exact.reader?.get()?.release()
        Exact.reader = java.lang.ref.WeakReference(this)
        moduleOwners?.subscribe()
    }

    /** Whether this activity's view is the one that reads the host. An activity that was replaced before it stopped
     * (Android starts its successor first) is not, and must tell the host nothing: its window, its settings and its
     * stop are no longer the app's. */
    private fun reads() = Exact.reader?.get() === this

    /** This activity's reader lets go of the host: its hosted views and their surfaces go, and the owner stops
     * telling its view. Once: at [onDestroy], or sooner when the activity that replaces it is made first. */
    private fun release() {
        Extensions.credentials.leaving(this)
        hatchReader?.takeIf { it.activity === this }?.activity = null
        requests.surfaces?.destroy()
        natives?.let { elements ->
            elements.destroyAll(keepPlayback = !isFinishing)
            elements.lifecycle.event(ViewLifecycle.STOP)
        }
        natives = null
        fields?.leaving()
        if (Fields.context === this) Fields.context = null
        if (!reads()) return
        moduleOwners?.unsubscribe()
        if (::view.isInitialized) view.stopMainWakes()
        Exact.reader = null
        Exact.owner?.let { it.published = {}; it.asked = null; it.chrome = {}; it.pointerIcon = {} }
        Exact.answered = {}
        Exact.turned = {}
    }

    /** The launch extras that reach exact2 as its environment, written before its library loads; the launching
     * intent's URL or share only when it [arrived] now. */
    private fun environment(arrived: Boolean) {
        Setup.environment(applicationContext, intent)
        if (arrived) {
            launchUrl()?.let { android.system.Os.setenv("EXACT_LAUNCH_URL", it, true) }
            // A share that starts the app is its launch location, claimed before the boot (LLP 1133.024 D5).
            Shares.request(this, intent)?.let { android.system.Os.setenv("EXACT_SHARE", it, true) }
        }
        // filters=0: a box's filter runs on the CPU, not as a RenderEffect (exact2's EXACT_FILTERS), to compare.
        if (intent.getStringExtra("filters") == "0") android.system.Os.setenv("EXACT_FILTERS", "0", true)
        if (!Setup.development) return
        // rows=0: no kept rows, every frame walks every row (exact2's EXACT_ROWS), to compare.
        if (intent.getStringExtra("rows") == "0") android.system.Os.setenv("EXACT_ROWS", "0", true)
        // imgvp=N: keep N viewports of decoded pictures (exact2's EXACT_IMAGE_VIEWPORTS; 12 by default).
        // moves=N: frames that may move the last paint before one paints (exact2's EXACT_MOVES).
        intent.getStringExtra("moves")?.let { android.system.Os.setenv("EXACT_MOVES", it, true) }
        // idle=N: paints a picture goes undrawn before its Android copy is freed (exact2's EXACT_IDLE_FRAMES).
        intent.getStringExtra("idle")?.let { android.system.Os.setenv("EXACT_IDLE_FRAMES", it, true) }
        intent.getStringExtra("slots")?.let { android.system.Os.setenv("EXACT_SLOTS", it, true) }
        // lower=0: the engine samples every animation (no reader-played layers; exact2's EXACT_LOWER), to compare.
        intent.getStringExtra("lower")?.let { android.system.Os.setenv("EXACT_LOWER", it, true) }
        // malloc=system: Android's allocator for exact2's allocations, not mimalloc (read at the library's first allocation).
        intent.getStringExtra("malloc")?.let { android.system.Os.setenv("EXACT_MALLOC", it, true) }
        // Benchmark builds expose only these allocator tuning options.
        listOf("mi_purge_delay", "mi_eager_commit", "mi_arena_eager_commit").forEach { k ->
            intent.getStringExtra(k)?.let { android.system.Os.setenv("MIMALLOC_" + k.removePrefix("mi_").uppercase(), it, true) }
        }
        listOf("x_agent", "x_auth_fixture", "x_hatches", "x_agent_storage", "x_agent_storage_fresh", "x_agent_stored", "x_agent_stored_file", "x_agent_restore_window", "x_plan", "x_store",
            "x_agent_epoch", "x_agent_seed", "x_agent_locale", "x_agent_format_locale", "x_agent_time_zone", "x_agent_platform",
            "x_agent_substitutes", "x_agent_fail_fetch", "x_agent_process", "x_agent_home", "x_agent_login_env",
            "x_agent_share", "x_agent_bind", "x_agent_pads", "x_agent_timing", "x_agent_presentation", "x_agent_chrome",
            "x_rows", "x_moves", "x_idle_frames", "x_slots", "x_lower", "x_row_reuse",
            "x_image_viewports", "x_defer_collections", "x_log_journal", "x_log_access", "x_log_fields",
            // The update store's origin and directory (LLP 1030.006 D7); a production bake ignores both.
            "x_update_origin", "x_update_dir").forEach { k ->
            intent.getStringExtra(k)?.let { android.system.Os.setenv("EXACT_" + k.removePrefix("x_").uppercase(), it, true) }
        }
        if (intent.getStringExtra("x_agent") == "1") {
            val tz = intent.getStringExtra("x_agent_time_zone")?.ifEmpty { null } ?: "UTC"
            android.system.Os.setenv("TZ", tz, true)
            java.util.TimeZone.setDefault(java.util.TimeZone.getTimeZone(tz))
        }
        // A move may carry layers' tracks ([applyMove]), so a row coming into view starts its animations without a
        // paint, and exact2 paints only by the frame new rows can show (movetracks=0: a paint within six moves).
        if (intent.getStringExtra("movetracks") != "0") android.system.Os.setenv("EXACT_MOVE_TRACKS", "1", true)
        // reuse=0: list rows built anew, not rebound (exact2's EXACT_ROW_REUSE, LLP 1078), to compare.
        intent.getStringExtra("reuse")?.let { android.system.Os.setenv("EXACT_ROW_REUSE", it, true) }
        Shadows.enabled = intent.getStringExtra("shadowmask") != "0"
        Exact.detachWait = intent.getStringExtra("detachwait") == "1"
        intent.getStringExtra("imgvp")?.let { android.system.Os.setenv("EXACT_IMAGE_VIEWPORTS", it, true) }
        intent.getStringExtra("poly")?.let { Polylines.on = it != "0" }
        intent.getStringExtra("mesh")?.let { Polylines.mesh = it != "0" }
        intent.getStringExtra("icons")?.let { Icons.on = it != "0" }
        intent.getStringExtra("scenario")?.let { android.system.Os.setenv("BENCH_SCENARIO", it, true) }
        android.system.Os.setenv("BENCH_FREEZE", if (intent.getStringExtra("freeze") == "1") "1" else "0", true)
        intent.getStringExtra("start")?.let { android.system.Os.setenv("BENCH_START_INDEX", it, true) }
        // kinds=17 (or a kind list): BENCH_KINDS, for an app whose source filters by it (as the Views app's `kinds`).
        intent.getStringExtra("kinds")?.let { android.system.Os.setenv("BENCH_KINDS", it, true) }
    }

    private companion object {
        var hatchesLooked = false
        var hatchReader: HatchReader? = null
    }
}
