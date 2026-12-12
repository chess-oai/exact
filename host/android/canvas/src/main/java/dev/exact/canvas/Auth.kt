package dev.exact.canvas

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContract
import androidx.browser.auth.AuthTabIntent
import androidx.browser.customtabs.CustomTabsCallback
import androidx.browser.customtabs.CustomTabsClient
import androidx.browser.customtabs.CustomTabsIntent
import androidx.browser.customtabs.CustomTabsServiceConnection
import androidx.browser.customtabs.CustomTabsSession
import androidx.core.app.ActivityOptionsCompat
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit

/** Only the wait lives in this process. Recreating the activity preserves it; killing the process does not. */
internal object Auth {
    private const val BOUND_MS = 10 * 60 * 1000L
    /** How long a fallback Custom Tab waits for its browser's session before opening without one: long enough for a
     * cold browser process to start, and all a stalled service can cost. */
    private const val BIND_MS = 1000L
    /** How long a tab reported hidden has to report itself minimized before its hiding counts as its close. Chrome
     * minimizes a tab to picture-in-picture by reporting it hidden and then minimized, one call after the other
     * (`CustomTabMinimizationManager`, Chrome 124 and later). */
    private const val MINIMIZING_MS = 500L
    private val handler = Handler(Looper.getMainLooper())
    /** Asks browsers for sessions. `newSession` and `warmup` are calls into the browser's process, so they must not
     * hold this looper, where the bind's deadline runs. One call runs at a time and four more may wait: a stalled
     * browser holds one thread, and tabs beyond those open without a session. */
    internal val sessions = ThreadPoolExecutor(1, 1, 0L, TimeUnit.MILLISECONDS, ArrayBlockingQueue(4)) { runnable ->
        Thread(runnable, "exact-auth-session").apply { isDaemon = true }
    }

    private class Wait(
        val callback: Uri,
        val state: String,
        val logout: Boolean,
        val timeout: Runnable,
        val expires: Long,
        var stopped: Boolean = false,
        var resultCode: Int? = null,
        var canceled: Boolean = false,
        var cancelTask: Runnable? = null,
        var tabs: Tabs? = null,
    ) {
        val scheme get() = callback.scheme?.takeIf { it.isNotEmpty() }?.lowercase()
        /** The browser said the tab closed: an Auth Tab's RESULT_CANCELED, or a session's report of the tab hidden
         * that no minimizing followed. */
        val closed get() = canceled || tabs?.tab == Tab.HIDDEN
        /** Returning after onStop without a callback cancels it: no Auth Tab result is coming, and no session has
         * reported the tab. */
        val returnCancels get() = resultCode == null && tabs.let { it == null || it.tab == Tab.UNREPORTED }
    }

    /** What a fallback Custom Tab's browser last reported through the session bound before the tab opened. The tab
     * opens in the activity's task, above it, so the activity comes back to the front only once the tab has closed or
     * been minimized. */
    private enum class Tab {
        UNREPORTED,
        SHOWN,
        /** With the activity in front: closed, unless a report of it minimized follows. */
        HIDDEN,
        /** In picture-in-picture beside the activity until restored. Its shown and hidden reports say nothing
         * meanwhile: Chrome shows the tab again whenever its activity restarts there. */
        MINIMIZED,
    }

    /** The Custom Tabs session bound to [browser] for wait [id] before its tab opens, so the browser reports the tab
     * from the moment it opens, ahead of the activity's onStop (LLP 1069.006 D5a). */
    private class Tabs(val id: Int, val wait: Wait, val browser: String, val context: Context) : CustomTabsServiceConnection() {
        var tab = Tab.UNREPORTED
        /** The session's, for the launch's SESSION extra. */
        var binder: IBinder? = null
        /** The tab's launch while it waits for the session: null once it ran or the wait ended. */
        var launch: Runnable? = null
        /** Until unbound. A refused bind is unbound too, which Context.bindService asks for. */
        var bound = false
        val unconnected = Runnable { lost(this) }
        val callback = object : CustomTabsCallback() {
            override fun onNavigationEvent(navigationEvent: Int, extras: Bundle?) {
                if (this@Tabs.tab == Tab.MINIMIZED) return
                when (navigationEvent) {
                    TAB_SHOWN -> reported(this@Tabs, Tab.SHOWN)
                    TAB_HIDDEN -> reported(this@Tabs, Tab.HIDDEN)
                }
            }
            override fun onMinimized(extras: Bundle) = reported(this@Tabs, Tab.MINIMIZED)
            override fun onUnminimized(extras: Bundle) = reported(this@Tabs, Tab.SHOWN)
        }
        override fun onCustomTabsServiceConnected(name: ComponentName, client: CustomTabsClient) = connected(this, client)
        override fun onServiceDisconnected(name: ComponentName?) = lost(this)
        override fun onBindingDied(name: ComponentName?) = lost(this)
        override fun onNullBinding(name: ComponentName?) = lost(this)
    }

    private val waits = HashMap<Int, Wait>()
    private var nextResult = 0
    private val contract = object : ActivityResultContract<Intent, Uri?>() {
        override fun createIntent(context: Context, input: Intent) = input
        override fun parseResult(resultCode: Int, intent: Intent?) = intent?.data
    }

    fun open(activity: ExactActivity, id: Int, url: String, callback: String, state: String, logout: Boolean = false) {
        end(id)
        val timeout = Runnable { end(id); Exact.answerQueued(id, "cancelled") }
        val wait = Wait(Uri.parse(callback), state, logout, timeout, SystemClock.elapsedRealtime() + BOUND_MS)
        waits[id] = wait
        val browser = try {
            tabsBrowser(activity, wait.scheme)
        } catch (_: RuntimeException) {
            // A package query the system refused (SecurityException) fails the launch it was for.
            end(id)
            Exact.answer(id, "failed")
            return
        }
        if (browser == null) return launch(activity, id, wait, url)
        val tabs = Tabs(id, wait, browser, activity.applicationContext)
        wait.tabs = tabs
        tabs.launch = Runnable {
            check(waits[id] === wait)
            // The tab opens above this activity, so only while it still reads the host and its wait has not expired
            // (D5a: a launch with no attached activity answers 499).
            if (Exact.reader?.get() !== activity || activity.isFinishing || SystemClock.elapsedRealtime() >= wait.expires) {
                end(id); Exact.answer(id, "cancelled")
            } else launch(activity, id, wait, url)
        }
        handler.postDelayed(tabs.unconnected, BIND_MS)
        tabs.bound = true
        val binding = try {
            CustomTabsClient.bindCustomTabsService(tabs.context, browser, tabs)
        } catch (_: RuntimeException) {
            // Refused (SecurityException) or failed after Android registered the connection, which unbinding releases.
            false
        }
        if (!binding) lost(tabs)
    }

    /** The browser whose session is bound before its tab opens: the one a custom-scheme callback's launch targets,
     * when that launch opens a Custom Tab rather than an Auth Tab. */
    private fun tabsBrowser(activity: ExactActivity, scheme: String?): String? {
        if (scheme == null || scheme == "http" || scheme == "https") return null
        val browser = SystemBrowser.first(activity) ?: return null
        return browser.takeIf { SystemBrowser.offersTabs(activity.packageManager, it) && !CustomTabsClient.isAuthTabSupported(activity, it) }
    }

    private fun launch(activity: ExactActivity, id: Int, wait: Wait, url: String) {
        val target = Uri.parse(url)
        val scheme = wait.scheme
        val https = scheme == "https"
        var reporting = false
        try {
            var attempted = false
            // HTTPS fallbacks need App Link navigation rather than a Custom Tab.
            SystemBrowser.launch(activity, target, browserOnly = true, customTabs = !https, start = { intent, options ->
                val retry = attempted
                attempted = true
                val browser = intent.`package`
                // On a disappearing-default retry, a custom-scheme wait falls back to a regular Custom Tab or browser.
                if (browser != null && scheme != null && scheme != "http" && (https || !retry) && CustomTabsClient.isAuthTabSupported(activity, browser)) {
                    // The Activity host adapts its platform result callback to Auth Tab's AndroidX launcher.
                    val code = 0x6000 + (nextResult++ and 0xfff)
                    wait.resultCode = code
                    val launcher = object : ActivityResultLauncher<Intent>() {
                        override fun launch(input: Intent, options: ActivityOptionsCompat?) {
                            activity.startActivityForResult(input, code, options?.toBundle())
                        }
                        override fun unregister() {}
                        override val contract: ActivityResultContract<Intent, *> get() = Auth.contract
                    }
                    val tab = AuthTabIntent.Builder().build()
                    tab.intent.setPackage(browser)
                    if (https) tab.launch(launcher, target, wait.callback.host!!, wait.callback.path!!)
                    else tab.launch(launcher, target, scheme)
                } else {
                    wait.resultCode = null
                    val tabs = wait.tabs?.takeIf { it.browser == browser && intent.hasExtra(SystemBrowser.SESSION) }
                    if (tabs != null) intent.putExtras(Bundle().apply { putBinder(SystemBrowser.SESSION, checkNotNull(tabs.binder)) })
                    activity.startActivity(intent, options)
                    reporting = tabs != null
                }
            })
        } catch (_: android.content.ActivityNotFoundException) {
            end(id)
            Exact.answer(id, "unavailable")
            return
        } catch (_: RuntimeException) {
            // The exception may carry the authorization URL. It never enters a log or the answer.
            end(id)
            Exact.answer(id, "failed")
            return
        }
        // A tab in another browser says nothing through this session.
        if (!reporting) wait.tabs?.let(::release)
        handler.postDelayed(wait.timeout, maxOf(0L, wait.expires - SystemClock.elapsedRealtime()))
        Exact.answer(id, "opened")
    }

    private fun connected(tabs: Tabs, client: CustomTabsClient) {
        if (tabs.launch == null) return
        val ask = Runnable {
            val session = try {
                // Warmed up before the launch, the browser starts its engine first, so it has the tab, and reports
                // it, sooner.
                client.newSession(tabs.callback)?.also { client.warmup(0) }
            } catch (_: RuntimeException) {
                null // The browser's own failure, carried back across its binder.
            }
            handler.post { if (session != null) sessionOpened(tabs, session) else lost(tabs) }
        }
        try {
            sessions.execute(ask)
        } catch (_: RejectedExecutionException) {
            lost(tabs)
        }
    }

    private fun sessionOpened(tabs: Tabs, session: CustomTabsSession) {
        // Late: the deadline opened the tab without it, or the wait ended.
        val launch = tabs.launch ?: return
        check(tabs.bound && tabs.wait.tabs === tabs)
        // CustomTabsSession keeps its binder package-private; its intent builder is the public way to the extra.
        tabs.binder = checkNotNull(CustomTabsIntent.Builder(session).build().intent.extras?.getBinder(SystemBrowser.SESSION))
        handler.removeCallbacks(tabs.unconnected)
        tabs.launch = null
        launch.run()
    }

    /** The session cannot report the tab: the bind or the session was refused, the bind stalled, or the browser's
     * service went away. A launch still waiting opens without it. An opened tab's wait falls back to a return after
     * onStop, and a stopped return or pending hidden close the session held answers now if the activity is in front. */
    private fun lost(tabs: Tabs) {
        val launch = tabs.launch
        val held = tabs.wait.tabs === tabs && (tabs.wait.stopped || tabs.tab == Tab.HIDDEN)
        release(tabs)
        if (launch != null) launch.run()
        else if (held && Exact.reader?.get()?.nativeResumed == true) { end(tabs.id); Exact.answerQueued(tabs.id, "cancelled") }
    }

    private fun release(tabs: Tabs) {
        handler.removeCallbacks(tabs.unconnected)
        tabs.launch = null
        if (tabs.wait.tabs === tabs) {
            tabs.wait.tabs = null
            cancelPending(tabs.wait)
        }
        if (tabs.bound) {
            tabs.bound = false
            tabs.context.unbindService(tabs)
        }
    }

    private fun reported(tabs: Tabs, tab: Tab) {
        val wait = tabs.wait
        if (wait.tabs !== tabs) return
        tabs.tab = tab
        cancelPending(wait)
        // Hidden with the activity in front: the tab above it closed or is minimizing, whether or not the activity
        // stopped first.
        if (tab == Tab.HIDDEN && Exact.reader?.get()?.nativeResumed == true) scheduleCancel(tabs.id, wait, MINIMIZING_MS)
    }

    fun end(id: Int) {
        waits.remove(id)?.let {
            handler.removeCallbacks(it.timeout)
            it.cancelTask?.let(handler::removeCallbacks)
            it.tabs?.let(::release)
        }
    }

    fun stopped(inMultiWindow: Boolean = false) {
        if (!inMultiWindow) waits.values.forEach { it.stopped = true }
    }

    private fun expire() {
        // Handler delays exclude deep sleep; the auth deadline includes it.
        val now = SystemClock.elapsedRealtime()
        val expired = waits.filterValues { now >= it.expires }.keys.toList()
        for (id in expired) { end(id); Exact.answerQueued(id, "cancelled") }
    }

    private fun scheduleCancel(id: Int, wait: Wait, delayMs: Long = 0) {
        wait.cancelTask?.let(handler::removeCallbacks)
        lateinit var task: Runnable
        task = Runnable { flushCanceled(id, task) }
        wait.cancelTask = task
        handler.postDelayed(task, delayMs)
    }

    private fun cancelPending(wait: Wait) {
        if (!wait.canceled) {
            wait.cancelTask?.let(handler::removeCallbacks)
            wait.cancelTask = null
        }
    }

    // The tab is already closed, so a pause after resume does not hold the answer back.
    private fun flushCanceled(id: Int, task: Runnable) {
        expire()
        val wait = waits[id] ?: return
        if (wait.cancelTask !== task) return
        wait.cancelTask = null
        // A callback at the endpoint since the post was the hidden tab's return, and a tab reported minimized or shown
        // since is open; an Auth Tab's cancellation is final.
        if (!wait.closed) return
        end(id)
        Exact.answerQueued(id, "cancelled")
    }

    /** Auth Tab settles through its result: RESULT_CANCELED is posted one looper turn after resume and answered on
     * the owner's handler queue, behind any singleTask callback intent's Exact.open, so a delivered callback leaves
     * settlement to the runner. A fallback Custom Tab whose browser reports it hidden with the activity in front,
     * before or after onStop, cancels the same way [MINIMIZING_MS] later, unless the browser reports it minimized or
     * shown by then. Once the session has reported the tab, a return after onStop keeps the wait while the session
     * lasts. Other browsers cancel on return after onStop; a pause alone can be a permission dialog or a focus change
     * while the browser is still open. In multi-window mode, stop and resume leave non-Auth-Tab waits open because the
     * browser can remain visible in another pane. */
    fun resumed(inMultiWindow: Boolean = false) {
        expire()
        val cancelled = if (inMultiWindow) emptyList()
        else waits.filterValues { it.stopped && it.returnCancels }.keys.toList()
        // A session that reported the tab holds a stopped return, which cancels if the session is lost ([lost]).
        waits.values.forEach { if (inMultiWindow || it.tabs == null) it.stopped = false }
        for (id in cancelled) { end(id); Exact.answerQueued(id, "cancelled") }
        for ((id, wait) in waits) {
            if (wait.canceled) scheduleCancel(id, wait)
            else if (wait.closed) scheduleCancel(id, wait, MINIMIZING_MS)
        }
    }

    fun result(activity: ExactActivity, code: Int, result: Int, data: Intent?): Boolean {
        if (code !in 0x6000..0x6fff) return false
        if (!Exact.live) return true
        expire()
        val id = waits.entries.firstOrNull { it.value.resultCode == code }?.key ?: return true
        val wait = waits.getValue(id)
        when (result) {
            AuthTabIntent.RESULT_OK -> {
                val uri = data?.data
                // Custom-scheme Auth Tab matches only the scheme; verify the full endpoint and claim
                // before counting it as a return for any other wait sharing this endpoint.
                if (uri != null && claims(activity, uri) && endpoint(wait.callback, uri)) {
                    returned(uri)
                    val https = wait.callback.scheme.equals("https", ignoreCase = true)
                    val otherAtEndpoint = waits.entries.any { it.key != id && endpoint(it.value.callback, uri) }
                    if (https && !otherAtEndpoint && uri.encodedAuthority?.contains('@') != true) {
                        val (states, hasResponse) = parsed(uri)
                        if ((states.singleOrNull() == wait.state || states.isEmpty() && wait.logout) && !(wait.logout && hasResponse)) {
                            Exact.open(uri.toString())
                            return true
                        }
                    }
                    end(id)
                    Exact.answer(id, "callback:$uri")
                } else {
                    end(id); Exact.answer(id, "failed")
                }
            }
            AuthTabIntent.RESULT_CANCELED -> {
                // A singleTask callback intent can close the Auth Tab and deliver RESULT_CANCELED
                // before onNewIntent (including across a pause/resume pair); post one looper turn
                // once resumed so any queued callback runs Exact.open ahead of cancellation.
                wait.canceled = true
                if (activity.nativeResumed || (activity.isFinishing && !activity.isChangingConfigurations)) {
                    scheduleCancel(id, wait)
                }
            }
            else -> { end(id); Exact.answer(id, "failed") }
        }
        return true
    }

    // Userinfo belongs to the endpoint but fails the runner's callback check.
    private fun endpoint(want: Uri, got: Uri): Boolean =
        want.scheme.equals(got.scheme, ignoreCase = true) &&
            want.encodedAuthority.equals(got.encodedAuthority?.substringAfterLast('@'), ignoreCase = true) &&
            want.encodedPath == got.encodedPath

    // Even a stale or another wait's callback at this endpoint caused this return; it is not a browser dismissal. The
    // tab it closed on its way back says nothing more for these waits, so an opened tab's session goes.
    private fun returned(uri: Uri): List<Wait> =
        waits.values.filter { endpoint(it.callback, uri) }.onEach { wait ->
            wait.stopped = false
            cancelPending(wait)
            wait.tabs?.takeIf { it.launch == null }?.let(::release)
        }

    private fun parsed(uri: Uri): Pair<List<String>, Boolean> {
        fun decode(text: String) = Uri.decode(text.replace("+", " "))
        val params = listOf(uri.encodedQuery, uri.encodedFragment).flatMap { part ->
            part.orEmpty().split('&').map { pair -> decode(pair.substringBefore('=')) to decode(pair.substringAfter('=', "")) }
        }
        val states = params.filter { it.first == "state" }.map { it.second }
        val hasResponse = params.any { it.first in setOf("code", "error", "id_token", "access_token") }
        return states to hasResponse
    }

    fun claims(context: Context, uri: Uri): Boolean {
        val text = context.packageManager.getApplicationInfo(context.packageName, PackageManager.GET_META_DATA)
            .metaData?.getString("dev.exact.auth.callbacks") ?: return false
        val callbacks = org.json.JSONArray(text)
        return (0 until callbacks.length()).any {
            val want = Uri.parse(callbacks.getString(it))
            endpoint(want, uri)
        }
    }

    /** Clear the activity's saved intent too: a callback is single use and must never become a launch location. */
    fun receive(activity: ExactActivity, intent: Intent): Boolean {
        val uri = intent.data ?: return false
        if (!claims(activity, uri)) return false
        intent.data = null
        if (Exact.live && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) {
            expire()
            val waiting = returned(uri)
            val (states, hasResponse) = parsed(uri)
            // The runner selects the matching sign-in first and rejects a logout's sign-in answer with 502;
            // a state-less return without one goes to the oldest logout (LLP 1069.006 D5a).
            if (waiting.any { it.state in states } || states.isEmpty() && !hasResponse && waiting.any { it.logout }) {
                Exact.open(uri.toString())
            }
        }
        return true
    }
}
