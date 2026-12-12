package dev.exact.canvas

import android.content.Context
import android.os.Handler
import android.os.Looper

/**
 * The process's host with no activity (LLP 1133.017 D7, D10): what a platform callback boots to raise a wake when
 * nothing shows the app. It is the host an activity leaves at its stop: hidden, it runs tasks and answers calls and
 * records no frame. An activity made later adopts it, as one made again does ([ExactActivity.onCreate]).
 */
internal object Headless {
    private val main = Handler(Looper.getMainLooper())

    /**
     * [ready] hears, on the main thread, whether the process has a booted host whose data module is active, with its
     * `"start": "load"` extensions made: a handler raised from then on has its data calls answered and its storage
     * configured. A process no activity has set up is set up here from what the application alone says: none of the
     * launch extras a development build reads, and no launch URL or share, which the first activity made over the
     * host gives it from its own intent ([ExactActivity.onCreate], [Exact.launch]).
     */
    fun session(context: Context, active: () -> Boolean = { true }, ready: (Boolean) -> Unit) {
        main.post {
            if (!active()) return@post ready(false)
            val app = context.applicationContext
            val wasLive = Exact.live
            if (!wasLive) start(app)
            val owner = Exact.owner
            // owner=0: the host is an activity's, on the main thread.
            if (owner == null) ready(false)
            // Behind the boot, this one's or an activity's, and the data module's activation.
            else {
                if (wasLive) {
                    val current = Exact.reader?.get()?.takeIf { it.nativeStarted } ?: app
                    val device = Device.read(current)
                    val pointer = Device.reportsFinePointer(current, device.tv)
                    if (!PointerWatch.isCurrent(device)) owner.configure(device, pointer)
                    else if (!agentCarried()) owner.finePointer(pointer)
                }
                owner.active { ok ->
                    val available = ok && active()
                    if (available) Extensions.firstFrame()
                    ready(available)
                }
            }
        }
    }

    private fun start(app: Context) {
        Exact.live = true
        Exact.unshown = true
        Setup.environment(app)
        val envBytes = Setup.environmentBytes()
        try { FilePicker.start(app) }
        catch (e: Exception) { android.util.Log.w("exact", "file picker: startup cleanup failed", e) }
        val owner = Owner(hwbuf = true, fast = true, android.os.Process.THREAD_PRIORITY_DEFAULT) { null }.also { Exact.owner = it }
        // Stopped from the start: no reader takes a frame.
        owner.running(false)
        owner.tell {
            Native.environment(envBytes)
            Native.trust(app)
            Native.assets(app.assets)
            Exits.report(app)
        }
        HttpNetworkWatch.start(app)
        Extensions.bind(app)
        Setup.assets(app)
        PointerWatch.start(app)
        val device = Device.read(app)
        owner.configure(device, Device.reportsFinePointer(app, device.tv))
        owner.colors(Palette.read(app))
        // The display's size stands for a window's: the activity that adopts the host tells its own.
        val metrics = app.resources.displayMetrics
        val scale = Device.scale(app)
        owner.window(metrics.widthPixels, metrics.heightPixels, scale, IntArray(16))
        owner.boot(metrics.widthPixels, metrics.heightPixels, scale, app.filesDir.absolutePath, app.noBackupFilesDir.absolutePath, false,
            started = Exact.hiddenAtBoot()) {}
    }
}

/** What a process's host needs before exact2's library loads and it boots, whoever sets the process up: an activity
 * or [Headless]. */
internal object Setup {
    var development: Boolean = false
        private set
    /** Whether the app opted into `quiet_push_when_shown` (LLP 1133.004 §9 P5): its readers then learn the visit of
     * each frame ([Native.visit]), and a push in front is not posted over the visit its tap opens ([PushLocation]). */
    @Volatile var quietPush: Boolean = false

    /** Write exact2's environment as the application alone decides it. */
    fun environment(app: Context, intent: android.content.Intent? = null) {
        Uncaught.install()
        android.system.Os.setenv("XDG_CACHE_HOME", app.cacheDir.absolutePath, true)
        // Rust's `temp_dir` is TMPDIR, else /data/local/tmp, which an app cannot write. API 29 sets none, and a
        // drive with no scratch store keeps its `app:/` files under it (`exact_painted::picker`).
        android.system.Os.setenv("TMPDIR", app.cacheDir.absolutePath, false)
        val meta = app.packageManager.getApplicationInfo(app.packageName, android.content.pm.PackageManager.GET_META_DATA).metaData
        development = meta?.getBoolean("dev.exact.development", false) == true
        quietPush = meta?.getBoolean("dev.exact.quiet_push_when_shown", false) == true
        if (development) {
            DevLoop.atLaunch(app, intent)?.let { android.system.Os.setenv("EXACT_DEV_PLAN", it, true) }
        }
        // The `protocol_handlers` this APK registers (LLP 1038 D8): exact2 puts a URL of one's scheme at its template's
        // `%s`, at launch and while the app runs, as the Apple hosts do with `ExactProtocolHandlers`.
        meta?.getString("dev.exact.protocol_handlers")?.let { android.system.Os.setenv("EXACT_PROTOCOL_HANDLERS", it, true) }
        // GPU modules (LLP 1009) come from this APK. Exported intents never select executable content.
        android.system.Os.setenv("EXACT_NATIVE_LIBS", app.applicationInfo.nativeLibraryDir, true)
        val videoPiP = meta?.getBoolean("dev.exact.video_pip") == true && app.packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_PICTURE_IN_PICTURE)
        android.system.Os.setenv("EXACT_ANDROID_VIDEO_PIP", if (videoPiP) "1" else "0", true)
        android.system.Os.setenv("EXACT_ANDROID_APK", app.applicationInfo.sourceDir, true)
        // The store's version and build number, which Observe reports as `service.version` and
        // `expo.app.build_number` (`modules/observe/android/launch.rs`).
        val info = app.packageManager.getPackageInfo(app.packageName, 0)
        info.versionName?.let { android.system.Os.setenv("EXACT_ANDROID_VERSION_NAME", it, true) }
        android.system.Os.setenv("EXACT_ANDROID_VERSION_CODE", info.longVersionCode.toString(), true)
        meta?.getString("dev.exact.eas_build_id")?.takeIf { it.isNotEmpty() }?.let { android.system.Os.setenv("EXACT_EAS_BUILD_ID", it, true) }
        android.system.Os.setenv("EXACT_MOVE_TRACKS", "1", true)
        // The logcat tag of the app's `console` lines, in every build (`host/painted/src/android.rs`, `console`): the
        // package name, as Apple's subsystem is the bundle identifier. A label can be localized and hold spaces.
        android.system.Os.setenv("EXACT_PACKAGE", app.packageName, true)
        // A box's filter runs as a RenderEffect (LLP 1172.023.001 D1), which Android 12 brought; before it, exact2 runs
        // the chain on the CPU.
        if (android.os.Build.VERSION.SDK_INT < 31) android.system.Os.setenv("EXACT_FILTERS", "0", true)
    }

    /** Capture the launch environment without triggering JNI or loading the native library. */
    fun environmentBytes(): ByteArray = android.system.Os.environ().joinToString("\u0000").toByteArray(Charsets.UTF_8)

    /** Called once, after the launch extras and before the library's first host thread. */
    fun nativeEnvironment() = Native.environment(environmentBytes())

    /** Prepare `filesDir/app` for this APK install, clearing stale files from any earlier install without eagerly
     * copying APK assets on the main thread. */
    fun assets(app: Context) = AssetRoot.prepare(app)
}
