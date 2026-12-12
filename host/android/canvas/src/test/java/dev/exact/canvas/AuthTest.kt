package dev.exact.canvas

import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.content.pm.ApplicationInfo
import android.content.pm.ResolveInfo
import android.content.pm.ServiceInfo
import android.net.Uri
import android.os.Bundle
import android.os.Looper
import android.os.SystemClock
import androidx.browser.auth.AuthTabIntent
import androidx.browser.customtabs.CustomTabsService
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowSystemClock
import java.time.Duration
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE, shadows = [AuthTest.Host::class, AuthTest.Environment::class])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class AuthTest {
    @Implements(Native::class, isInAndroidSdk = false)
    class Host {
        companion object {
            val urls = Collections.synchronizedList(ArrayList<String>())
            val answers = Collections.synchronizedList(ArrayList<Pair<Int, String?>>())
            val opened = Collections.synchronizedList(ArrayList<Int>())
            val calls = Collections.synchronizedList(ArrayList<String>())
            val pending = java.util.concurrent.atomic.AtomicReference<IntArray?>()
            @JvmStatic @Implementation fun __staticInitializer__() {}
            @JvmStatic @Implementation fun open(url: String) { calls += "open:$url"; urls += url }
            @JvmStatic @Implementation fun answer(id: Int, answer: String?) {
                if (answer == "opened") opened += id else { calls += "answer:$id:$answer"; answers += id to answer }
            }
            @JvmStatic @Implementation fun requests(): IntArray? = pending.getAndSet(null)
            @JvmStatic @Implementation fun background(applying: Boolean) = -1.0
        }
    }

    @Implements(android.system.Os::class)
    class Environment {
        companion object {
            val values = HashMap<String, String?>()
            @JvmStatic @Implementation fun environ(): Array<String> = values.map { "${it.key}=${it.value}" }.toTypedArray()
            @JvmStatic @Implementation fun setenv(name: String, value: String?, overwrite: Boolean) {
                if (overwrite || name !in values) values[name] = value
            }
        }
    }

    // Robolectric's manifest-free Activity has no display context until its window is attached.
    class Reader : ExactActivity() {
        val attempts = ArrayList<String?>()
        val missing = HashSet<String>()
        var multiWindow = false
        override fun isInMultiWindowMode() = multiWindow
        override fun startActivity(intent: Intent, options: Bundle?) {
            attempts += intent.`package`
            if (intent.`package` in missing) throw ActivityNotFoundException()
            super.startActivity(intent, options)
        }
        @Deprecated("Activity's own")
        override fun startActivityForResult(intent: Intent, requestCode: Int, options: Bundle?) {
            if (requestCode >= 0) {
                attempts += intent.`package`
                if (intent.`package` in missing) throw ActivityNotFoundException()
            }
            super.startActivityForResult(intent, requestCode, options)
        }
        override fun getDisplay(): android.view.Display =
            getSystemService(android.hardware.display.DisplayManager::class.java).getDisplay(0)
    }

    private fun intent(url: String? = null) = Intent(Intent.ACTION_VIEW, url?.let(Uri::parse))
        .putExtra("owner", "0").putExtra("asyncboot", "0").putExtra("splashfade", "1").putExtra("warmlaunch", "0")
    private var controller = Robolectric.buildActivity(Reader::class.java, intent())
    private val activity get() = controller.get()

    @Before fun setup() {
        Host.urls.clear(); Host.answers.clear(); Host.opened.clear(); Host.calls.clear(); Host.pending.set(null); Environment.values.clear()
        Exact.owner = null; Exact.reader = null; Exact.live = true
        // These browsers' Custom Tabs services refuse a session, so a tab opens at once ([AuthTabsTest] binds one).
        shadowOf(RuntimeEnvironment.getApplication()).declareActionUnbindable(SystemBrowser.SERVICE)
        callbacks("[\"app.test:/cb\"]")
        controller.create().start().resume()
    }

    private fun callbacks(json: String) {
        val info = activity.packageManager.getApplicationInfo(activity.packageName, 0)
        info.metaData = Bundle().apply { putString("dev.exact.auth.callbacks", json) }
        shadowOf(activity.packageManager).addPackage(android.content.pm.PackageInfo().apply {
            packageName = activity.packageName; applicationInfo = info
        })
    }

    @After fun finish() {
        (1..4).forEach { Auth.end(it) }
        controller.pause().stop().destroy()
        Exact.live = false
    }

    private fun browser(tabs: Boolean, pkg: String = "test.browser", priority: Int = 0, allWeb: Boolean = true, separateFilters: Boolean = false) {
        val manager = shadowOf(activity.packageManager)
        val info = ResolveInfo().apply {
            this.priority = priority
            isDefault = true
            filter = IntentFilter(Intent.ACTION_VIEW).apply {
                addCategory(Intent.CATEGORY_BROWSABLE)
                addCategory(Intent.CATEGORY_DEFAULT)
                addDataScheme("https")
                if (allWeb && !separateFilters) addDataScheme("http")
            }
            activityInfo = ActivityInfo().apply {
                packageName = pkg; name = "Browser"
                applicationInfo = ApplicationInfo().apply { packageName = pkg }
            }
        }
        manager.addResolveInfoForIntent(Intent(Intent.ACTION_VIEW, Uri.parse("https://")), info)
        if (allWeb) manager.addResolveInfoForIntent(Intent(Intent.ACTION_VIEW, Uri.parse("http://")), ResolveInfo(info).apply {
            if (separateFilters) filter = IntentFilter(Intent.ACTION_VIEW).apply {
                addCategory(Intent.CATEGORY_BROWSABLE)
                addCategory(Intent.CATEGORY_DEFAULT)
                addDataScheme("http")
            }
        })
        if (tabs) manager.addResolveInfoForIntent(Intent(SystemBrowser.SERVICE).setPackage(pkg), ResolveInfo().apply {
            serviceInfo = ServiceInfo().apply { packageName = pkg; name = "Tabs" }
        })
    }

    @Test fun separateHttpAndHttpsFiltersQualifyTheDefaultBrowser() {
        browser(false, "test.default", priority = 10, separateFilters = true)
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        assertTrue(Host.answers.isEmpty())
        assertEquals("test.default", shadowOf(activity).nextStartedActivity.`package`)
        browser(true, "test.other")
        Auth.open(activity, 2, "https://login.test/authorize", "app.test:/cb", "s1")
        assertEquals("test.default", shadowOf(activity).nextStartedActivity.`package`)
    }

    private fun authTabBrowser(pkg: String = "test.browser", priority: Int = 0) {
        browser(true, pkg, priority)
        val service = ResolveInfo().apply {
            serviceInfo = ServiceInfo().apply { packageName = pkg; name = "Tabs" }
            filter = IntentFilter(SystemBrowser.SERVICE).apply { addCategory(CustomTabsService.CATEGORY_AUTH_TAB) }
        }
        shadowOf(activity.packageManager).addResolveInfoForIntent(Intent(SystemBrowser.SERVICE), service)
    }

    @Test fun httpsUsesAuthTabAndDeliversTheConvexCallbackFromItsResult() {
        authTabBrowser()
        callbacks("[\"https://app.test/cb\"]")
        Auth.open(activity, 1, "https://login.test/authorize", "https://app.test/cb", "s1")
        val opened = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(opened)
        assertTrue(opened.intent.getBooleanExtra(AuthTabIntent.EXTRA_LAUNCH_AUTH_TAB, false))
        assertEquals("app.test", opened.intent.getStringExtra(AuthTabIntent.EXTRA_HTTPS_REDIRECT_HOST))
        assertEquals("/cb", opened.intent.getStringExtra(AuthTabIntent.EXTRA_HTTPS_REDIRECT_PATH))
        controller.pause().stop().start().resume()
        assertTrue(Host.answers.isEmpty())
        val returned = "https://app.test/cb?convexAuthCode=secret&state=s1"
        shadowOf(activity).receiveResult(opened.intent, AuthTabIntent.RESULT_OK, intent(returned))
        assertEquals(listOf(returned), Host.urls)
        Auth.end(1)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertTrue(Host.answers.isEmpty())
    }

    @Test fun anOlderBrowserReturnsThroughTheExactHttpsAppLink() {
        browser(true)
        callbacks("[\"https://app.test/cb\"]")
        Auth.open(activity, 1, "https://login.test/authorize", "https://app.test/cb", "s1")
        val opened = shadowOf(activity).nextStartedActivity
        assertFalse(opened.getBooleanExtra(AuthTabIntent.EXTRA_LAUNCH_AUTH_TAB, false))
        assertEquals(Intent.ACTION_VIEW, opened.action)
        assertEquals("test.browser", opened.`package`)
        assertFalse(opened.hasExtra(SystemBrowser.SESSION))
        controller.pause().stop()
        controller.newIntent(intent("https://app.test/cb?convexAuthError=denied&state=stale")).start().resume()
        assertTrue(Host.urls.isEmpty())
        assertTrue(Host.answers.isEmpty())
        val returned = "https://app.test/cb?convexAuthCode=secret&state=s1"
        controller.newIntent(intent(returned))
        assertEquals(listOf(returned), Host.urls)
        assertNull(activity.intent.data)
    }

    @Test fun authTabVerificationFailureCancelsOnlyItsOwnWait() {
        authTabBrowser()
        callbacks("[\"https://app.test/cb\"]")
        Auth.open(activity, 1, "https://login.test/authorize", "https://app.test/cb", "s1")
        val first = shadowOf(activity).nextStartedActivityForResult
        Auth.end(1)
        Auth.open(activity, 2, "https://login.test/authorize", "https://app.test/cb", "s2")
        val second = shadowOf(activity).nextStartedActivityForResult
        Auth.result(activity, first.requestCode, AuthTabIntent.RESULT_CANCELED, null)
        assertTrue(Host.answers.isEmpty())
        Auth.result(activity, second.requestCode, AuthTabIntent.RESULT_VERIFICATION_FAILED, null)
        assertEquals(listOf(2 to "failed"), Host.answers)
        assertTrue(Host.urls.isEmpty())
    }

    @Test fun anUnclaimedAuthTabResultFailsWithoutLeavingAWait() {
        authTabBrowser()
        val callback = "https://app.test/.exact/auth/callback"
        Auth.open(activity, 1, "https://login.test/authorize", callback, "s1")
        val opened = shadowOf(activity).nextStartedActivityForResult
        Auth.result(activity, opened.requestCode, AuthTabIntent.RESULT_OK, intent("$callback?convexAuthCode=secret&state=s1"))
        assertEquals(listOf(1 to "failed"), Host.answers)
        assertTrue(Host.urls.isEmpty())
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(listOf(1 to "failed"), Host.answers)
    }

    @Test fun aPlainDefaultBrowserWinsOverAnotherBrowsersCustomTabs() {
        browser(true, "test.tabs")
        browser(false, "test.default", priority = 10)
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        val opened = shadowOf(activity).nextStartedActivity
        assertEquals("test.default", opened.`package`)
        assertFalse(opened.hasExtra(SystemBrowser.SESSION))
    }

    @Test fun noDefaultAsksThePersonToChooseBetweenBrowsers() {
        shadowOf(activity.packageManager).setShouldShowActivityChooser(true)
        browser(true, "test.tabs")
        browser(false, "test.plain")
        for (callback in listOf("app.test:/cb", "https://app.test/cb")) {
            Auth.open(activity, 1, "https://login.test/authorize", callback, "s1")
            val opened = shadowOf(activity).nextStartedActivity
            assertEquals(Intent.ACTION_CHOOSER, opened.action)
            val first = opened.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
            val rest = opened.getParcelableArrayExtra(Intent.EXTRA_INITIAL_INTENTS)!!.map { it as Intent }
            val choices = listOf(first) + rest
            assertEquals(setOf("test.tabs", "test.plain"), choices.map { it.`package` }.toSet())
            assertTrue(choices.all { it.action == Intent.ACTION_VIEW && it.dataString == "https://login.test/authorize" })
            assertEquals(callback == "app.test:/cb", choices.single { it.`package` == "test.tabs" }.hasExtra(SystemBrowser.SESSION))
            assertFalse(choices.single { it.`package` == "test.plain" }.hasExtra(SystemBrowser.SESSION))
        }
    }

    @Test fun aCustomTabsServiceDoesNotMakeALinkHandlerABrowser() {
        browser(true, "test.link", priority = 10, allWeb = false)
        browser(false, "test.browser")
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        assertEquals("test.browser", shadowOf(activity).nextStartedActivity.`package`)
    }

    @Test fun aMissingDefaultTriesTheOtherBrowserBeforeReportingUnavailability() {
        browser(true, "test.default", priority = 10)
        browser(false, "test.other")
        activity.missing += "test.default"
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        assertEquals(listOf("test.default", "test.other"), activity.attempts)
        assertEquals("test.other", shadowOf(activity).nextStartedActivity.`package`)
        assertTrue(Host.answers.isEmpty())
    }

    @Test fun customTabReturnsThroughTheActivityIntentAndDoesNotBecomeItsSavedLocation() {
        browser(true)
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        val opened = shadowOf(activity).nextStartedActivity
        assertEquals("test.browser", opened.`package`)
        assertTrue(opened.hasExtra(SystemBrowser.SESSION))
        assertEquals("https://login.test/authorize", opened.dataString)
        val url = "app.test:/cb?code=secret&state=s1"
        controller.newIntent(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
        assertEquals(listOf(url), Host.urls)
        assertNull(activity.intent.data)
        assertTrue(Host.answers.isEmpty())
        Auth.end(1)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertTrue(Host.answers.isEmpty())
    }

    @Test fun aFragmentCallbackKeepsItsParametersAndLeavesRejectionToTheRunner() {
        browser(true)
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s +😀")
        val url = "app.test:/cb?tracking=1#state=s+%2B%F0%9F%98%80&id_token=token&code=hybrid"
        controller.newIntent(intent(url))
        assertEquals(listOf(url), Host.urls)
        assertNull(activity.intent.data)
        Host.urls.clear()
        controller.newIntent(intent("app.test:/cb#state=wrong"))
        assertTrue(Host.urls.isEmpty())
        for (suffix in listOf("?state=wrong#state=s+%2B%F0%9F%98%80", "?state=s+%2B%F0%9F%98%80#state=wrong", "#state=s+%2B%F0%9F%98%80&state=wrong")) {
            val malformed = "app.test:/cb$suffix"
            controller.newIntent(intent(malformed))
            assertEquals(malformed, Host.urls.last())
            assertNull(activity.intent.data)
        }
        Auth.end(1)
        Host.urls.clear()
        Auth.open(activity, 2, "https://login.test/logout", "app.test:/cb", "s", true)
        // A state-less sign-in answer is addressed to no logout; the logout's state addresses one.
        for (suffix in listOf("#error=denied", "#code=one")) {
            controller.newIntent(intent("app.test:/cb$suffix"))
            assertTrue(Host.urls.isEmpty())
            assertNull(activity.intent.data)
        }
        for (suffix in listOf("#id_token=t&state=s", "?access_token=t&state=s", "")) {
            val returned = "app.test:/cb$suffix"
            controller.newIntent(intent(returned))
            assertEquals(returned, Host.urls.last())
            assertNull(activity.intent.data)
        }
        Host.urls.clear()
        controller.newIntent(intent("app.test:/cb#state=wrong"))
        assertTrue(Host.urls.isEmpty())
    }

    private fun authRequest(id: Int, state: String = "s1", logout: Boolean = false): IntArray {
        val body = ArrayList<Int>()
        for (text in listOf("https://login.test/authorize", "app.test:/cb", state)) {
            val bytes = text.toByteArray(Charsets.UTF_8)
            body += bytes.size
            bytes.toList().chunked(4).forEach { chunk ->
                body += chunk.foldIndexed(0) { i, word, byte -> word or ((byte.toInt() and 255) shl (i * 8)) }
            }
        }
        body += if (logout) 1 else 0
        return intArrayOf(17, id, body.size) + body.toIntArray()
    }

    @Test fun filesDeliveredByTheOwnerAfterDestructionAreCancelled() {
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }
            .get(owner) as LooperThread
        Exact.owner = owner
        owner.running(false)
        owner.asked = Requests(activity)::perform
        try {
            controller.pause().stop().destroy()
            assertNull(Exact.reader)
            owner.call { Host.pending.set(intArrayOf(18, 377, 3, 42, 0, 0)) }
            owner.ask { }
            shadowOf(Looper.getMainLooper()).idle()
            owner.ask { }
            assertEquals(listOf(377 to "file picker: activity unavailable"), Host.answers)
            assertNull(shadowOf(activity).nextStartedActivityForResult)
        } finally {
            Exact.owner = null
            thread.quitSafely(); thread.join(5000)
            assertFalse(thread.isAlive)
            controller = Robolectric.buildActivity(Reader::class.java, intent())
            controller.create().start().resume()
        }
    }

    @Test fun authDeliveredByTheOwnerAfterDestructionIsCancelled() {
        browser(true)
        Auth.open(activity, 2, "https://login.test/authorize", "app.test:/cb", "s1")
        shadowOf(activity).nextStartedActivity
        assertEquals(listOf(2), Host.opened)
        Host.opened.clear()
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }
            .get(owner) as LooperThread
        Exact.owner = owner
        owner.running(false)
        owner.asked = Requests(activity)::perform
        try {
            controller.pause().stop().destroy()
            assertNull(Exact.reader)
            owner.call { Host.pending.set(intArrayOf(19, 3, 1, 2) + authRequest(1)) }
            owner.ask { } // Request delivery is now queued on main.
            shadowOf(Looper.getMainLooper()).idle()
            owner.ask { } // The cancellation has reached the owner.
            assertEquals(listOf(1 to "cancelled"), Host.answers)
            assertTrue(Host.opened.isEmpty())
            assertNull(shadowOf(activity).nextStartedActivity)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
            owner.ask { }
            assertEquals(listOf(1 to "cancelled"), Host.answers)
        } finally {
            Exact.owner = null
            thread.quitSafely(); thread.join(5000)
            assertFalse(thread.isAlive)
            controller = Robolectric.buildActivity(Reader::class.java, intent())
            controller.create().start().resume()
        }
    }

    @Test fun aHostlessCustomSchemeCallbackIsClaimedAndDelivered() {
        browser(true)
        val requests = Requests(activity)
        requests.perform(authRequest(1))
        assertEquals(listOf(1), Host.opened)
        assertEquals("https://login.test/authorize", shadowOf(activity).nextStartedActivity.dataString)
        val uri = Uri.parse("app.test:/cb?code=secret&state=s1")
        assertNull(uri.encodedAuthority)
        assertTrue(Auth.claims(activity, uri))
        val callback = intent(uri.toString())
        assertTrue(Auth.receive(activity, callback))
        assertEquals(listOf(uri.toString()), Host.urls)
        assertNull(callback.data)
        requests.perform(intArrayOf(19, 2, 1, 1))
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertTrue(Host.answers.isEmpty())
    }

    @Test fun aDeclaredEndpointWithoutALiveWaitDoesNotSuppressReturnCancellation() {
        browser(true)
        callbacks("[\"app.test:/cb\",\"app.test:/other\"]")
        assertTrue(Auth.claims(activity, Uri.parse("app.test:/other")))
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        controller.pause().stop()
        controller.newIntent(intent("app.test:/other?code=secret&state=s1")).start().resume()
        assertTrue(Host.urls.isEmpty())
        assertNull(activity.intent.data)
        assertEquals(listOf(1 to "cancelled"), Host.answers)
    }

    @Test fun userinfoOnTheLiveEndpointIsDeliveredForTheRunnerToReject() {
        browser(true)
        callbacks("[\"app.test://host/cb\"]")
        Auth.open(activity, 1, "https://login.test/authorize", "app.test://host/cb", "s1")
        controller.pause().stop()
        val url = "app.test://secret@host/cb?state=s1"
        controller.newIntent(intent(url)).start().resume()
        assertEquals(listOf(url), Host.urls)
        assertNull(activity.intent.data)
        assertTrue(Host.answers.isEmpty())
        // The runner ends the wait after settling the callback with 502.
        Auth.end(1)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertTrue(Host.answers.isEmpty())
    }

    private val links = listOf("app.test:/inbox", "app.test://host/cb", "app.test:/cb/", "app.test:/%63b")

    @Test fun sameSchemeOrdinaryLinksReachWarmNavigation() {
        for (url in links) {
            controller.newIntent(intent(url))
            assertEquals(url, Host.urls.lastOrNull())
            assertEquals(url, activity.intent.dataString)
        }
    }

    @Test fun sameSchemeOrdinaryLinksReachColdNavigation() {
        for (url in links) {
            controller.pause().stop().destroy()
            Exact.live = false
            controller = Robolectric.buildActivity(Reader::class.java, intent(url))
            controller.create().start().resume()
            assertEquals(url, Environment.values["EXACT_LAUNCH_URL"])
        }
    }

    @Test fun registeredProtocolHandlersReachExact2AndTheirLinksReachNavigation() {
        val handlers = "[{\"protocol\":\"sscontrol\",\"url\":\"/open?u=%s\"}]"
        val info = activity.packageManager.getApplicationInfo(activity.packageName, 0)
        info.metaData = Bundle().apply { putString("dev.exact.auth.callbacks", "[\"app.test:/cb\"]"); putString("dev.exact.protocol_handlers", handlers) }
        shadowOf(activity.packageManager).addPackage(android.content.pm.PackageInfo().apply {
            packageName = activity.packageName; applicationInfo = info
        })
        val url = "sscontrol://ficha/7?x=1#top"
        controller.pause().stop().destroy()
        Exact.live = false
        controller = Robolectric.buildActivity(Reader::class.java, intent(url))
        controller.create().start().resume()
        // Cold: the handlers and the whole URL, which exact2 puts at the template.
        assertEquals(handlers, Environment.values["EXACT_PROTOCOL_HANDLERS"])
        assertEquals(url, Environment.values["EXACT_LAUNCH_URL"])
        // Warm: the URL as given, to `Exact.open`.
        controller.newIntent(intent("sscontrol://urgencies"))
        assertEquals("sscontrol://urgencies", Host.urls.lastOrNull())
    }

    @Test fun customSchemeDeliveredDuringRecreationOrWhileStoppedArrivesOnce() {
        controller.pause().stop().destroy()
        Exact.live = false
        val original = intent("notes:///links?from=cold#part")
        controller = Robolectric.buildActivity(Reader::class.java, original)
        controller.create().start().resume()
        assertEquals(original.dataString, Environment.values["EXACT_LAUNCH_URL"])
        val saved = Bundle()
        controller.pause().saveInstanceState(saved).stop().destroy()
        controller = Robolectric.buildActivity(Reader::class.java, original)
        controller.create(saved)
        val first = "notes:///links?from=recreation"
        controller.newIntent(intent(first)).start().resume()
        val second = "notes://links?from=stopped"
        controller.pause().stop().newIntent(intent(second)).restart().start().resume()
        controller.pause().saveInstanceState(saved).stop().destroy()
        controller = Robolectric.buildActivity(Reader::class.java, intent(second))
        controller.create(saved).start().resume()
        assertEquals(listOf(first, second), Host.urls)
    }

    @Test fun aCallbackRecreatesTheActivityWithSavedStateInTheLiveProcess() {
        browser(true)
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        val saved = Bundle()
        controller.pause().saveInstanceState(saved).stop().destroy()
        val url = "app.test:/cb?code=secret&state=s1"
        controller = Robolectric.buildActivity(Reader::class.java, intent(url))
        controller.create(saved).start().resume()
        assertEquals(listOf(url), Host.urls)
        assertNull(activity.intent.data)
        assertTrue(Host.answers.isEmpty())
    }

    @Test fun coldAndHistoryCallbacksAreDroppedThroughOnCreate() {
        for (cold in listOf(true, false)) {
            controller.pause().stop().destroy()
            Exact.live = !cold
            val launch = intent("app.test:/cb?code=secret&state=s1")
            if (!cold) launch.addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)
            controller = Robolectric.buildActivity(Reader::class.java, launch)
            controller.create().start().resume()
            assertTrue(Host.urls.isEmpty())
            assertNull(activity.intent.data)
            assertNotEquals("app.test:/cb?code=secret&state=s1", Environment.values["EXACT_LAUNCH_URL"])
        }
    }

    @Test fun aStopThenResumeWithoutACallbackCancelsImmediately() {
        browser(true)
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        controller.pause().stop().start().resume()
        assertEquals(listOf(1 to "cancelled"), Host.answers)
    }

    @Test fun aNonCallbackViewIntentCancelsTheWaitingSignInOnReturn() {
        browser(true)
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        controller.pause().stop()
        val url = "app.test:/inbox"
        controller.newIntent(intent(url)).start().resume()
        assertEquals(listOf(url), Host.urls)
        assertEquals(url, activity.intent.dataString)
        assertEquals(listOf(1 to "cancelled"), Host.answers)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(listOf(1 to "cancelled"), Host.answers)
    }

    @Test fun aPauseWithoutAStopKeepsTheWait() {
        browser(true)
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        // A permission dialog or a multi-window transition can pause without stopping the activity.
        controller.pause().resume()
        assertTrue(Host.answers.isEmpty())
        val url = "app.test:/cb?code=secret&state=s1"
        controller.newIntent(intent(url))
        assertEquals(listOf(url), Host.urls)
    }

    @Test fun recreationWithoutAResponseCancelsTheProcessWait() {
        browser(true)
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        val saved = Bundle()
        controller.pause().saveInstanceState(saved).stop().destroy()
        controller = Robolectric.buildActivity(Reader::class.java, intent())
        controller.create(saved).start().resume()
        assertEquals(listOf(1 to "cancelled"), Host.answers)
    }

    @Test fun aResponseBeforeResumeLeavesRejectionToTheRunner() {
        browser(true)
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        controller.pause().stop()
        val url = "app.test:/cb?code=x&state=s1&state=s1"
        controller.newIntent(intent(url)).start().resume()
        assertEquals(listOf(url), Host.urls)
        assertTrue(Host.answers.isEmpty())
    }

    @Test fun aStaleTabCannotEndTheRetryOrTurnItsResumeIntoCancellation() {
        browser(true)
        val requests = Requests(activity)
        requests.perform(authRequest(1))
        controller.pause().stop().start().resume()
        assertEquals(listOf(1 to "cancelled"), Host.answers)
        Host.answers.clear()
        requests.perform(authRequest(2, "s2"))
        controller.pause().stop()
        controller.newIntent(intent("app.test:/cb?code=old&state=s1")).start().resume()
        assertTrue(Host.urls.isEmpty())
        assertTrue(Host.answers.isEmpty())
        assertNull(activity.intent.data)
        controller.pause().stop()
        controller.newIntent(intent("app.test:/cb?code=missing-state")).start().resume()
        assertTrue(Host.urls.isEmpty())
        assertTrue(Host.answers.isEmpty())
        val url = "app.test:/cb?code=new&st%61te=%73%32"
        controller.newIntent(intent(url))
        assertEquals(listOf(url), Host.urls)
        assertTrue(Host.answers.isEmpty())
    }

    @Test fun sameEndpointWaitsReceiveOnlyTheirOwnState() {
        browser(true)
        val requests = Requests(activity)
        requests.perform(authRequest(1))
        requests.perform(authRequest(2, "s2"))
        controller.pause().stop()
        val second = "app.test:/cb?state=s2"
        controller.newIntent(intent(second)).start().resume()
        assertEquals(listOf(second), Host.urls)
        assertTrue(Host.answers.isEmpty())
        Auth.end(2)
        val first = "app.test:/cb?state=s1"
        controller.newIntent(intent(first))
        assertEquals(listOf(second, first), Host.urls)
        assertTrue(Host.answers.isEmpty())
        // A later ordinary return still cancels: callback suppression lasts one resume.
        controller.pause().stop().start().resume()
        assertEquals(listOf(1 to "cancelled"), Host.answers)
    }

    @Test fun aLogoutForwardsItsOwnResponseForImmediateRunnerRejection() {
        browser(true)
        val requests = Requests(activity)
        requests.perform(authRequest(1, "sign-in"))
        requests.perform(authRequest(2, "logout", logout = true))
        controller.pause().stop()
        controller.newIntent(intent("app.test:/cb#code=unaddressed")).start().resume()
        assertTrue(Host.urls.isEmpty())
        val rejected = "app.test:/cb?code=sign-in-code&state=logout"
        controller.newIntent(intent(rejected))
        assertEquals(listOf(rejected), Host.urls)
        Auth.end(2)
        Host.urls.clear()
        val signIn = "app.test:/cb?code=sign-in-code&state=sign-in"
        controller.newIntent(intent(signIn))
        assertEquals(listOf(signIn), Host.urls)
        Auth.end(1)
        requests.perform(authRequest(2, "logout", logout = true))
        controller.newIntent(intent("app.test:/cb#id_token=unexpected"))
        assertEquals(listOf(signIn), Host.urls)
        val returned = "app.test:/cb"
        controller.newIntent(intent(returned))
        assertEquals(listOf(signIn, returned), Host.urls)
        Auth.end(2)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertTrue(Host.answers.isEmpty())
    }

    @Test fun defaultBrowserWaitsUntilTheBoundAndForgettingCancelsOnlyTheWait() {
        browser(false)
        Auth.open(activity, 2, "https://login.test/authorize", "app.test:/cb", "s1")
        assertEquals("test.browser", shadowOf(activity).nextStartedActivity.`package`)
        // With no return to the activity, the wait still has a bound.
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(9))
        assertTrue(Host.answers.isEmpty())
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(1))
        assertEquals(listOf(2 to "cancelled"), Host.answers)
        Auth.open(activity, 3, "https://login.test/authorize", "app.test:/cb", "s1")
        Auth.end(3)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(1, Host.answers.size)
    }

    @Test fun aCallbackAfterDeepSleepExpiresTheWaitWithoutForwardingTheUrl() {
        browser(true)
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        controller.pause().stop()
        val uptime = SystemClock.uptimeMillis()
        val elapsed = SystemClock.elapsedRealtime()
        ShadowSystemClock.simulateDeepSleep(Duration.ofMinutes(11))
        assertEquals(uptime, SystemClock.uptimeMillis())
        assertEquals(elapsed + Duration.ofMinutes(11).toMillis(), SystemClock.elapsedRealtime())
        assertTrue(Host.answers.isEmpty())
        val callback = intent("app.test:/cb?code=secret&state=s1")
        assertTrue(Auth.receive(activity, callback))
        assertNull(callback.data)
        assertTrue(Host.urls.isEmpty())
        assertEquals(listOf(1 to "cancelled"), Host.answers)
        controller.start().resume()
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(listOf(1 to "cancelled"), Host.answers)
    }

    @Test fun resumeAfterDeepSleepEmitsCancellationAfterTheDeadline() {
        browser(true)
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        controller.pause().stop()
        controller.newIntent(intent("app.test:/cb?code=x&state=s1"))
        assertEquals(1, Host.urls.size)
        val uptime = SystemClock.uptimeMillis()
        ShadowSystemClock.simulateDeepSleep(Duration.ofMinutes(11))
        assertEquals(uptime, SystemClock.uptimeMillis())
        assertTrue(Host.answers.isEmpty())
        controller.start().resume()
        assertEquals(listOf(1 to "cancelled"), Host.answers)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(listOf(1 to "cancelled"), Host.answers)
    }

    @Test fun noBrowserReportsUnavailabilityWithoutTheAuthorizationUrl() {
        Auth.open(activity, 4, "https://login.test/authorize?secret=value", "app.test:/cb", "s1")
        assertEquals(listOf(4 to "unavailable"), Host.answers)
        assertNull(shadowOf(activity).nextStartedActivity)
    }

    @Test fun customSchemeUsesAuthTabAndVerifiesFullHostAndPathOnOk() {
        authTabBrowser()
        callbacks("[\"app.test://auth.host/cb\",\"app.test:/cb\"]")
        Auth.open(activity, 1, "https://login.test/authorize/1", "app.test://auth.host/cb", "s1")
        val opened = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(opened)
        assertTrue(opened.requestCode in 0x6000..0x6fff)
        assertEquals("test.browser", opened.intent.`package`)
        assertEquals("https://login.test/authorize/1", opened.intent.dataString)
        assertTrue(opened.intent.getBooleanExtra(AuthTabIntent.EXTRA_LAUNCH_AUTH_TAB, false))
        assertEquals("app.test", opened.intent.getStringExtra(AuthTabIntent.EXTRA_REDIRECT_SCHEME))
        assertNull(opened.intent.getStringExtra(AuthTabIntent.EXTRA_HTTPS_REDIRECT_HOST))
        assertNull(opened.intent.getStringExtra(AuthTabIntent.EXTRA_HTTPS_REDIRECT_PATH))
        controller.pause().stop().start().resume()
        assertTrue(Host.answers.isEmpty())
        val returned = "app.test://auth.host/cb?code=secret&state=s1"
        shadowOf(activity).receiveResult(opened.intent, AuthTabIntent.RESULT_OK, intent(returned))
        assertEquals(listOf(1 to "callback:$returned"), Host.answers)
        assertTrue(Host.urls.isEmpty())
        Auth.open(activity, 2, "https://login.test/authorize/2", "app.test:/cb", "s2")
        val hostless = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(hostless)
        assertTrue(hostless.requestCode in 0x6000..0x6fff)
        assertEquals("app.test", hostless.intent.getStringExtra(AuthTabIntent.EXTRA_REDIRECT_SCHEME))
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        val back = "app.test:/cb?code=hostless&state=s2"
        shadowOf(activity).receiveResult(hostless.intent, AuthTabIntent.RESULT_OK, intent(back))
        assertEquals(listOf(1 to "callback:$returned", 2 to "callback:$back"), Host.answers)
        assertTrue(Host.urls.isEmpty())
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(2, Host.answers.size)
    }

    @Test fun customSchemeAuthTabCanceledBeforeOnStopCancelsImmediately() {
        authTabBrowser()
        callbacks("[\"app.test://auth.host/cb\"]")
        Auth.open(activity, 1, "https://login.test/authorize/1", "app.test://auth.host/cb", "s1")
        val opened = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(opened)
        assertTrue(opened.requestCode in 0x6000..0x6fff)
        controller.pause()
        shadowOf(activity).receiveResult(opened.intent, AuthTabIntent.RESULT_CANCELED, null)
        // Posted one looper turn after resume so any queued singleTask callback intent runs first.
        assertTrue(Host.answers.isEmpty())
        controller.resume()
        assertTrue(Host.answers.isEmpty())
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf(1 to "cancelled"), Host.answers)
        assertTrue(Host.urls.isEmpty())

        // Multi-window Back while already resumed settles on the next looper turn.
        Auth.open(activity, 2, "https://login.test/authorize/2", "app.test://auth.host/cb", "s2")
        val second = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(second)
        assertTrue(second.requestCode in 0x6000..0x6fff)
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        shadowOf(activity).receiveResult(second.intent, AuthTabIntent.RESULT_CANCELED, null)
        assertEquals(listOf(1 to "cancelled"), Host.answers)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf(1 to "cancelled", 2 to "cancelled"), Host.answers)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(listOf(1 to "cancelled", 2 to "cancelled"), Host.answers)
        assertTrue(Host.urls.isEmpty())
    }

    @Test fun singleTaskCallbackIntentWinsOverAuthTabCanceledInBothOrders() {
        authTabBrowser()
        callbacks("[\"app.test://auth.host/cb\"]")

        // Order 1: RESULT_CANCELED arrives before onNewIntent on the same return.
        Auth.open(activity, 1, "https://login.test/authorize/1", "app.test://auth.host/cb", "s1")
        val first = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(first)
        controller.pause()
        shadowOf(activity).receiveResult(first.intent, AuthTabIntent.RESULT_CANCELED, null)
        val firstCallback = "app.test://auth.host/cb?code=one&state=s1"
        controller.newIntent(intent(firstCallback))
        controller.resume()
        assertEquals(listOf(firstCallback), Host.urls)
        assertNull(activity.intent.data)
        assertTrue(Host.answers.isEmpty())
        Auth.end(1)
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(Host.answers.isEmpty())

        // Order 2: onNewIntent arrives before RESULT_CANCELED on the same return.
        Host.urls.clear()
        Auth.open(activity, 2, "https://login.test/authorize/2", "app.test://auth.host/cb", "s2")
        val second = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(second)
        controller.pause().stop()
        val secondCallback = "app.test://auth.host/cb?code=two&state=s2"
        controller.newIntent(intent(secondCallback))
        shadowOf(activity).receiveResult(second.intent, AuthTabIntent.RESULT_CANCELED, null)
        controller.start().resume()
        assertEquals(listOf(secondCallback), Host.urls)
        assertNull(activity.intent.data)
        assertTrue(Host.answers.isEmpty())
        Auth.end(2)
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(Host.answers.isEmpty())

        // A wrong-state intent does not suppress RESULT_CANCELED once the Auth Tab has closed.
        Host.urls.clear()
        Auth.open(activity, 3, "https://login.test/authorize/3", "app.test://auth.host/cb", "s3")
        val third = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(third)
        controller.pause()
        shadowOf(activity).receiveResult(third.intent, AuthTabIntent.RESULT_CANCELED, null)
        controller.newIntent(intent("app.test://auth.host/cb?code=stale&state=wrong"))
        controller.resume()
        assertTrue(Host.answers.isEmpty())
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(Host.urls.isEmpty())
        assertNull(activity.intent.data)
        assertEquals(listOf(3 to "cancelled"), Host.answers)

        // Already resumed: a queued callback intent still wins before the deferred cancellation runs.
        Host.answers.clear()
        Auth.open(activity, 4, "https://login.test/authorize/4", "app.test://auth.host/cb", "s4")
        val fourth = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(fourth)
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        shadowOf(activity).receiveResult(fourth.intent, AuthTabIntent.RESULT_CANCELED, null)
        val fourthCallback = "app.test://auth.host/cb?code=four&state=s4"
        controller.newIntent(intent(fourthCallback))
        assertEquals(listOf(fourthCallback), Host.urls)
        assertTrue(Host.answers.isEmpty())
        Auth.end(4)
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(Host.answers.isEmpty())
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertTrue(Host.answers.isEmpty())
    }

    @Test fun pauseCancelResumeThenMatchingIntentOrdersOpenAheadOfCancel() {
        authTabBrowser()
        callbacks("[\"app.test://auth.host/cb\"]")

        // Android can pause and resume around onActivityResult while the matching onNewIntent is queued behind it.
        Auth.open(activity, 1, "https://login.test/authorize/1", "app.test://auth.host/cb", "s1")
        val first = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(first)
        Host.calls.clear()
        controller.pause()
        shadowOf(activity).receiveResult(first.intent, AuthTabIntent.RESULT_CANCELED, null)
        controller.resume()
        assertTrue(Host.answers.isEmpty())
        val firstCallback = "app.test://auth.host/cb?code=queued&state=s1"
        controller.newIntent(intent(firstCallback))
        assertEquals(listOf("open:$firstCallback"), Host.calls)
        assertNull(activity.intent.data)
        // Without runner settlement (Auth.end), cancellation follows Exact.open in order on the owner thread.
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf("open:$firstCallback", "answer:1:cancelled"), Host.calls)

        // A malformed callback intent never suppresses cancellation on Android; the runner decides settlement.
        Auth.open(activity, 2, "https://login.test/authorize/2", "app.test://auth.host/cb", "s2")
        val second = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(second)
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        Host.calls.clear()
        val malformed = "app.test://a b@auth.host/cb?state=s2"
        controller.pause()
        controller.newIntent(intent(malformed))
        shadowOf(activity).receiveResult(second.intent, AuthTabIntent.RESULT_CANCELED, null)
        controller.resume()
        assertEquals(listOf("open:$malformed"), Host.calls)
        assertNull(activity.intent.data)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf("open:$malformed", "answer:2:cancelled"), Host.calls)
    }

    @Test fun customSchemeAuthTabCanceledStillSettlesIfActivityPausesBeforeIdle() {
        authTabBrowser()
        callbacks("[\"app.test://auth.host/cb\"]")

        // Confirmed RESULT_CANCELED scheduled on resume must settle even if the activity pauses again before idle.
        Auth.open(activity, 1, "https://login.test/authorize/1", "app.test://auth.host/cb", "s1")
        val first = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(first)
        controller.pause()
        shadowOf(activity).receiveResult(first.intent, AuthTabIntent.RESULT_CANCELED, null)
        assertTrue(Host.answers.isEmpty())
        controller.resume()
        assertTrue(Host.answers.isEmpty())
        controller.pause()
        assertTrue(Host.answers.isEmpty())
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf(1 to "cancelled"), Host.answers)
        assertTrue(Host.urls.isEmpty())
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(listOf(1 to "cancelled"), Host.answers)

        // A queued matching callback delivered before the second pause still runs ahead of the trailing cancellation.
        controller.resume()
        Host.calls.clear()
        Auth.open(activity, 2, "https://login.test/authorize/2", "app.test://auth.host/cb", "s2")
        val second = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(second)
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        val callback = "app.test://auth.host/cb?code=queued&state=s2"
        controller.pause()
        shadowOf(activity).receiveResult(second.intent, AuthTabIntent.RESULT_CANCELED, null)
        controller.resume()
        controller.newIntent(intent(callback))
        controller.pause()
        assertEquals(listOf("open:$callback"), Host.calls)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf("open:$callback", "answer:2:cancelled"), Host.calls)
        controller.resume()
    }

    @Test fun ownerThreadAgentTurnDoesNotOvertakeCallbackOpenWithTrailingAuthTabCancel() {
        authTabBrowser()
        callbacks("[\"app.test://auth.host/cb\"]")
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }
            .get(owner) as LooperThread
        val agent = Executors.newSingleThreadExecutor()
        val holding = CountDownLatch(1)
        val queued = CountDownLatch(1)
        Exact.owner = owner
        owner.running(false)
        try {
            Auth.open(activity, 1, "https://login.test/authorize/1", "app.test://auth.host/cb", "s1")
            val first = shadowOf(activity).nextStartedActivityForResult
            assertNotNull(first)
            // Pause as the Auth Tab opens and drain the "opened" acknowledgement before holding the owner thread.
            controller.pause()
            owner.ask { }
            Host.calls.clear()
            Host.urls.clear()
            Host.answers.clear()

            val turn = agent.submit<String> {
                owner.ask {
                    holding.countDown()
                    assertTrue(queued.await(10, TimeUnit.SECONDS))
                    owner.agentTurn(null)
                }
            }
            assertTrue(holding.await(10, TimeUnit.SECONDS))

            // While an agent operation holds the owner thread, a singleTask callback closes the Auth Tab:
            // RESULT_CANCELED -> matching intent -> resume -> idle. Nothing here pauses: onPause drains the store
            // through the owner thread this turn holds.
            val callback = "app.test://auth.host/cb?code=queued&state=s1"
            shadowOf(activity).receiveResult(first.intent, AuthTabIntent.RESULT_CANCELED, null)
            controller.newIntent(intent(callback))
            controller.resume()
            shadowOf(Looper.getMainLooper()).idle()

            // OwnerReplies must not drain the trailing cancellation ahead of the queued Native.open job.
            queued.countDown()
            assertEquals("[]", turn.get(10, TimeUnit.SECONDS))

            // Once the agent turn finishes, the owner handler runs Native.open strictly ahead of Native.answer.
            owner.ask { }
            assertEquals(listOf("open:$callback", "answer:1:cancelled"), Host.calls.toList())
            assertEquals(listOf(callback), Host.urls.toList())
            assertEquals(listOf(1 to "cancelled"), Host.answers.toList())

            // Without a callback intent, fast Back still delivers cancellation on the owner thread.
            Auth.open(activity, 2, "https://login.test/authorize/2", "app.test://auth.host/cb", "s2")
            val second = shadowOf(activity).nextStartedActivityForResult
            assertNotNull(second)
            assertNull(shadowOf(activity).nextStartedActivityForResult)
            controller.pause()
            shadowOf(activity).receiveResult(second.intent, AuthTabIntent.RESULT_CANCELED, null)
            controller.resume()
            shadowOf(Looper.getMainLooper()).idle()
            owner.ask { }
            assertEquals(listOf("open:$callback", "answer:1:cancelled", "answer:2:cancelled"), Host.calls.toList())
            assertEquals(listOf(1 to "cancelled", 2 to "cancelled"), Host.answers.toList())
        } finally {
            queued.countDown()
            Exact.owner = null
            agent.shutdownNow()
            thread.quitSafely(); thread.join(5000)
            assertFalse(thread.isAlive)
        }
    }

    @Test fun customSchemeAuthTabRejectsWrongEndpointAndAnswersMatchingEndpointById() {
        authTabBrowser()
        callbacks("[\"app.test://auth.host/cb\",\"app.test://other.host/cb\",\"app.test://auth.host/other\",\"app.test:/cb\"]")
        val wrongEndpoint = listOf(
            "app.test://other.host/cb?code=secret&state=s1",
            "app.test://auth.host/other?code=secret&state=s1",
            "app.test:/cb?code=secret&state=s1",
        )
        for ((index, uri) in wrongEndpoint.withIndex()) {
            val id = index + 1
            Auth.open(activity, id, "https://login.test/authorize/$id", "app.test://auth.host/cb", "s1")
            val opened = shadowOf(activity).nextStartedActivityForResult
            assertNotNull(opened)
            assertTrue(opened.requestCode in 0x6000..0x6fff)
            shadowOf(activity).receiveResult(opened.intent, AuthTabIntent.RESULT_OK, intent(uri))
            assertEquals(id to "failed", Host.answers.last())
            assertTrue(Host.urls.isEmpty())
        }
        // A matching endpoint with wrong state is ended locally and forwarded by id for runner 502 rejection.
        val wrongState = "app.test://auth.host/cb?code=secret&state=wrong"
        Auth.open(activity, 4, "https://login.test/authorize/4", "app.test://auth.host/cb", "s1")
        val opened = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(opened)
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        shadowOf(activity).receiveResult(opened.intent, AuthTabIntent.RESULT_OK, intent(wrongState))
        assertEquals(4 to "callback:$wrongState", Host.answers.last())
        assertTrue(Host.urls.isEmpty())
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(wrongEndpoint.size + 1, Host.answers.size)
    }

    @Test fun reverseOrderStatelessCustomSchemeAuthTabLogoutsKeepTheirOwnRequestIds() {
        authTabBrowser()
        Auth.open(activity, 1, "https://login.test/logout/1", "app.test:/cb", "s1", logout = true)
        val first = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(first)
        Auth.open(activity, 2, "https://login.test/logout/2", "app.test:/cb", "s2", logout = true)
        val second = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(second)
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        assertNotEquals(first.requestCode, second.requestCode)
        shadowOf(activity).receiveResult(second.intent, AuthTabIntent.RESULT_OK, intent("app.test:/cb"))
        assertEquals(listOf(2 to "callback:app.test:/cb"), Host.answers)
        assertTrue(Host.urls.isEmpty())
        shadowOf(activity).receiveResult(first.intent, AuthTabIntent.RESULT_OK, intent("app.test:/cb"))
        assertEquals(listOf(2 to "callback:app.test:/cb", 1 to "callback:app.test:/cb"), Host.answers)
        assertTrue(Host.urls.isEmpty())
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(2, Host.answers.size)
    }

    @Test fun statelessManifestLogoutUsesOpenWhileAuthTabResultUsesRequestId() {
        authTabBrowser("test.authtab", priority = 10)
        browser(true, "test.older")
        Auth.open(activity, 1, "https://login.test/logout/1", "app.test:/cb", "s1", logout = true)
        val authTab = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(authTab)
        assertEquals("test.authtab", authTab.intent.`package`)
        assertTrue(authTab.requestCode in 0x6000..0x6fff)

        activity.missing += "test.authtab"
        Auth.open(activity, 2, "https://login.test/logout/2", "app.test:/cb", "s2", logout = true)
        val fallback = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(fallback)
        assertEquals("test.older", fallback.intent.`package`)
        assertEquals(-1, fallback.requestCode)
        assertNull(shadowOf(activity).nextStartedActivityForResult)

        // A manifest intent carries no browser request id; forward to Exact.open so the runner applies oldest-live.
        controller.pause().stop()
        controller.newIntent(intent("app.test:/cb")).start().resume()
        assertEquals(listOf("app.test:/cb"), Host.urls)
        assertTrue(Host.answers.isEmpty())
        assertNull(activity.intent.data)
        Auth.end(1)
        shadowOf(activity).receiveResult(authTab.intent, AuthTabIntent.RESULT_CANCELED, null)
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(Host.answers.isEmpty())
        Auth.end(2)

        // An Auth Tab activity result supplies the request id and settles its own ticket while keeping the fallback live.
        Host.urls.clear()
        Auth.open(activity, 3, "https://login.test/logout/3", "app.test:/cb", "s3", logout = true)
        val olderFallback = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(olderFallback)
        assertEquals("test.older", olderFallback.intent.`package`)
        assertEquals(-1, olderFallback.requestCode)
        activity.missing.clear()
        Auth.open(activity, 4, "https://login.test/logout/4", "app.test:/cb", "s4", logout = true)
        val newerTab = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(newerTab)
        assertEquals("test.authtab", newerTab.intent.`package`)
        assertTrue(newerTab.requestCode in 0x6000..0x6fff)
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        controller.pause().stop()
        shadowOf(activity).receiveResult(newerTab.intent, AuthTabIntent.RESULT_OK, intent("app.test:/cb"))
        controller.start().resume()
        assertEquals(listOf(4 to "callback:app.test:/cb"), Host.answers)
        assertTrue(Host.urls.isEmpty())
        controller.pause().stop().start().resume()
        assertEquals(listOf(4 to "callback:app.test:/cb", 3 to "cancelled"), Host.answers)
    }

    @Test fun httpsAuthTabResultWithSharedEndpointOrWrongStateAnswersById() {
        authTabBrowser()
        callbacks("[\"https://app.test/cb\"]")
        Auth.open(activity, 1, "https://login.test/authorize/1", "https://app.test/cb", "s1")
        val signIn = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(signIn)
        Auth.open(activity, 2, "https://login.test/logout/2", "https://app.test/cb", "s1", logout = true)
        val logout = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(logout)
        // A sign-in response returned from the logout's Auth Tab settles only the logout's ticket by id (for 502).
        val misdirected = "https://app.test/cb?code=x&state=s1"
        shadowOf(activity).receiveResult(logout.intent, AuthTabIntent.RESULT_OK, intent(misdirected))
        assertEquals(listOf(2 to "callback:$misdirected"), Host.answers)
        assertTrue(Host.urls.isEmpty())
        // With only the sign-in left at the endpoint, its valid HTTPS result preserves Exact.open delivery.
        val valid = "https://app.test/cb?code=ok&state=s1"
        shadowOf(activity).receiveResult(signIn.intent, AuthTabIntent.RESULT_OK, intent(valid))
        assertEquals(listOf(valid), Host.urls)
        Auth.end(1)
        // A wrong-state HTTPS Auth Tab result answers by id for immediate runner 502 rejection.
        Auth.open(activity, 3, "https://login.test/authorize/3", "https://app.test/cb", "s3")
        val third = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(third)
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        val wrongState = "https://app.test/cb?code=x&state=wrong"
        shadowOf(activity).receiveResult(third.intent, AuthTabIntent.RESULT_OK, intent(wrongState))
        assertEquals(listOf(2 to "callback:$misdirected", 3 to "callback:$wrongState"), Host.answers)
        assertEquals(listOf(valid), Host.urls)
    }

    @Test fun rejectedAuthTabWrongEndpointDoesNotClearUnrelatedFallbackStoppedMarker() {
        callbacks("[\"app.test:/a\",\"app.test:/b\"]")
        browser(true, "test.older")
        Auth.open(activity, 1, "https://login.test/authorize/1", "app.test:/a", "s1")
        val fallback = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(fallback)
        assertEquals(-1, fallback.requestCode)
        authTabBrowser("test.authtab", priority = 10)
        Auth.open(activity, 2, "https://login.test/authorize/2", "app.test:/b", "s2")
        val opened = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(opened)
        assertTrue(opened.requestCode in 0x6000..0x6fff)
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        controller.pause().stop()
        // Wait 2 opened for /b returns claimed /a: reject wait 2 without clearing wait 1's stopped marker.
        shadowOf(activity).receiveResult(opened.intent, AuthTabIntent.RESULT_OK, intent("app.test:/a?code=x&state=s2"))
        assertEquals(listOf(2 to "failed"), Host.answers)
        assertTrue(Host.urls.isEmpty())
        controller.start().resume()
        assertEquals(listOf(2 to "failed", 1 to "cancelled"), Host.answers)
        assertTrue(Host.urls.isEmpty())
    }

    @Test fun authTabResultClearsStoppedMarkerForFallbackWaitAtSameEndpoint() {
        browser(true, "test.older")
        Auth.open(activity, 1, "https://login.test/authorize/1", "app.test:/cb", "s1")
        val fallback = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(fallback)
        assertEquals("test.older", fallback.intent.`package`)
        assertEquals(-1, fallback.requestCode)
        authTabBrowser("test.authtab", priority = 10)
        Auth.open(activity, 2, "https://login.test/authorize/2", "app.test:/cb", "s2")
        val opened = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(opened)
        assertEquals("test.authtab", opened.intent.`package`)
        assertTrue(opened.requestCode in 0x6000..0x6fff)
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        controller.pause().stop()
        val second = "app.test:/cb?code=two&state=s2"
        shadowOf(activity).receiveResult(opened.intent, AuthTabIntent.RESULT_OK, intent(second))
        controller.start().resume()
        assertEquals(listOf(2 to "callback:$second"), Host.answers)
        val first = "app.test:/cb?code=one&state=s1"
        controller.newIntent(intent(first))
        assertEquals(listOf(first), Host.urls)
        // Suppression lasts one resume: a later stop and return without a callback still cancels the fallback wait.
        controller.pause().stop().start().resume()
        assertEquals(listOf(2 to "callback:$second", 1 to "cancelled"), Host.answers)
    }

    @Test fun retiredAuthTabResultsDoNotMutateLiveFallbackStoppedMarkers() {
        callbacks("[\"app.test:/a\",\"app.test:/b\"]")
        authTabBrowser("test.authtab", priority = 10)
        browser(true, "test.older")
        Auth.open(activity, 1, "https://login.test/authorize/1", "app.test:/a", "s1")
        val oldTab = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(oldTab)
        assertEquals("test.authtab", oldTab.intent.`package`)
        assertTrue(oldTab.requestCode in 0x6000..0x6fff)
        Auth.end(1)

        activity.missing += "test.authtab"
        Auth.open(activity, 2, "https://login.test/authorize/2", "app.test:/b", "s2")
        val liveFallback = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(liveFallback)
        assertEquals("test.older", liveFallback.intent.`package`)
        assertEquals(-1, liveFallback.requestCode)

        // A retired tab for /a returning declared /b must be discarded without clearing wait 2's stopped flag.
        controller.pause().stop()
        shadowOf(activity).receiveResult(oldTab.intent, AuthTabIntent.RESULT_OK, intent("app.test:/b?code=old&state=s1"))
        assertTrue(Host.answers.isEmpty())
        assertTrue(Host.urls.isEmpty())
        controller.start().resume()
        assertEquals(listOf(2 to "cancelled"), Host.answers)
        assertTrue(Host.urls.isEmpty())

        // Unknown request codes and retired RESULT_CANCELED are also discarded before mutating any live wait.
        Auth.open(activity, 3, "https://login.test/authorize/3", "app.test:/b", "s3")
        val anotherFallback = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(anotherFallback)
        assertEquals("test.older", anotherFallback.intent.`package`)
        assertEquals(-1, anotherFallback.requestCode)
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        controller.pause().stop()
        assertTrue(Auth.result(activity, 0x6fff, AuthTabIntent.RESULT_OK, intent("app.test:/b?code=unknown&state=s3")))
        shadowOf(activity).receiveResult(oldTab.intent, AuthTabIntent.RESULT_CANCELED, null)
        assertEquals(listOf(2 to "cancelled"), Host.answers)
        controller.start().resume()
        assertEquals(listOf(2 to "cancelled", 3 to "cancelled"), Host.answers)
        assertTrue(Host.urls.isEmpty())
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(listOf(2 to "cancelled", 3 to "cancelled"), Host.answers)
    }

    @Test fun customSchemeAuthTabKeepsWaitOnResumeWithoutResultAndCancelsWhenSingleTaskClosesIt() {
        authTabBrowser()
        callbacks("[\"app.test://auth.host/cb\"]")
        Auth.open(activity, 1, "https://login.test/authorize/1", "app.test://auth.host/cb", "s1")
        val first = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(first)
        controller.pause().stop()
        val link = "app.test:/inbox"
        // Returning without an activity result does not cancel the Auth Tab wait in Auth.resumed().
        controller.newIntent(intent(link)).start().resume()
        assertEquals(listOf(link), Host.urls)
        assertEquals(link, activity.intent.dataString)
        assertTrue(Host.answers.isEmpty())
        val returned = "app.test://auth.host/cb?code=secret&state=s1"
        shadowOf(activity).receiveResult(first.intent, AuthTabIntent.RESULT_OK, intent(returned))
        assertEquals(listOf(1 to "callback:$returned"), Host.answers)
        assertEquals(listOf(link), Host.urls)
        // On Android, an ordinary singleTask link clears activities above MainActivity and delivers RESULT_CANCELED.
        Auth.open(activity, 2, "https://login.test/authorize/2", "app.test://auth.host/cb", "s2")
        val second = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(second)
        controller.pause().stop()
        shadowOf(activity).receiveResult(second.intent, AuthTabIntent.RESULT_CANCELED, null)
        controller.newIntent(intent(link)).start().resume()
        assertEquals(listOf(1 to "callback:$returned"), Host.answers)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf(1 to "callback:$returned", 2 to "cancelled"), Host.answers)
        assertEquals(listOf(link, link), Host.urls)

        // Reverse order (ordinary link intent before RESULT_CANCELED) cancels on resume too.
        Auth.open(activity, 3, "https://login.test/authorize/3", "app.test://auth.host/cb", "s3")
        val third = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(third)
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        controller.pause().stop()
        controller.newIntent(intent(link))
        shadowOf(activity).receiveResult(third.intent, AuthTabIntent.RESULT_CANCELED, null)
        controller.start().resume()
        assertEquals(listOf(1 to "callback:$returned", 2 to "cancelled"), Host.answers)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf(1 to "callback:$returned", 2 to "cancelled", 3 to "cancelled"), Host.answers)
        assertEquals(listOf(link, link, link), Host.urls)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(3, Host.answers.size)
    }

    @Test fun customSchemeFallsBackWhenAuthTabIsUnsupportedOrDisappears() {
        browser(true, "test.older")
        Auth.open(activity, 1, "https://login.test/authorize/1", "app.test:/cb", "s1")
        val older = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(older)
        assertEquals(-1, older.requestCode)
        assertEquals("test.older", older.intent.`package`)
        assertFalse(older.intent.getBooleanExtra(AuthTabIntent.EXTRA_LAUNCH_AUTH_TAB, false))
        assertNull(older.intent.getStringExtra(AuthTabIntent.EXTRA_REDIRECT_SCHEME))
        assertTrue(older.intent.hasExtra(SystemBrowser.SESSION))
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        controller.pause().stop().start().resume()
        assertEquals(listOf(1 to "cancelled"), Host.answers)

        Host.answers.clear()
        activity.attempts.clear()
        authTabBrowser("test.default", priority = 10)
        activity.missing += "test.default"
        Auth.open(activity, 2, "https://login.test/authorize/2", "app.test:/cb", "s2")
        assertEquals(listOf("test.default", "test.older"), activity.attempts)
        val fallback = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(fallback)
        assertEquals(-1, fallback.requestCode)
        assertEquals("test.older", fallback.intent.`package`)
        assertFalse(fallback.intent.getBooleanExtra(AuthTabIntent.EXTRA_LAUNCH_AUTH_TAB, false))
        assertTrue(fallback.intent.hasExtra(SystemBrowser.SESSION))
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        assertTrue(Host.answers.isEmpty())
        controller.pause().stop().start().resume()
        assertEquals(listOf(2 to "cancelled"), Host.answers)
    }

    @Test fun customSchemeDisappearingDefaultFallsBackToCustomTabOrChooser() {
        authTabBrowser("test.default", priority = 10)
        authTabBrowser("test.second")
        activity.missing += "test.default"
        Auth.open(activity, 1, "https://login.test/authorize/1", "app.test:/cb", "s1")
        assertEquals(listOf("test.default", "test.second"), activity.attempts)
        val fallback = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(fallback)
        assertEquals(-1, fallback.requestCode)
        assertEquals("test.second", fallback.intent.`package`)
        assertFalse(fallback.intent.getBooleanExtra(AuthTabIntent.EXTRA_LAUNCH_AUTH_TAB, false))
        assertNull(fallback.intent.getStringExtra(AuthTabIntent.EXTRA_REDIRECT_SCHEME))
        assertTrue(fallback.intent.hasExtra(SystemBrowser.SESSION))
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        assertTrue(Host.answers.isEmpty())
        // resultCode was cleared on retry, so return after onStop cancels on the regular Custom Tab path.
        controller.pause().stop().start().resume()
        assertEquals(listOf(1 to "cancelled"), Host.answers)

        Host.answers.clear()
        activity.attempts.clear()
        authTabBrowser("test.third")
        Auth.open(activity, 2, "https://login.test/authorize/2", "app.test:/cb", "s2")
        assertEquals(listOf("test.default", null), activity.attempts)
        val chooser = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(chooser)
        assertEquals(-1, chooser.requestCode)
        assertEquals(Intent.ACTION_CHOOSER, chooser.intent.action)
        assertFalse(chooser.intent.getBooleanExtra(AuthTabIntent.EXTRA_LAUNCH_AUTH_TAB, false))
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        controller.pause().stop().start().resume()
        assertEquals(listOf(2 to "cancelled"), Host.answers)
    }

    @Test fun customSchemeWithNoDefaultOpensChooserEvenWhenABrowserSupportsAuthTab() {
        shadowOf(activity.packageManager).setShouldShowActivityChooser(true)
        authTabBrowser("test.authtab")
        browser(false, "test.plain")
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        val opened = shadowOf(activity).nextStartedActivityForResult
        assertNotNull(opened)
        assertEquals(-1, opened.requestCode)
        assertEquals(Intent.ACTION_CHOOSER, opened.intent.action)
        assertFalse(opened.intent.getBooleanExtra(AuthTabIntent.EXTRA_LAUNCH_AUTH_TAB, false))
        assertNull(shadowOf(activity).nextStartedActivityForResult)
        controller.pause().stop().start().resume()
        assertEquals(listOf(1 to "cancelled"), Host.answers)
    }

    @Test fun stoppingAndResumingInSplitScreenKeepsAPlainBrowserWaitAliveForItsCallback() {
        browser(false, "test.plain")
        activity.multiWindow = true
        Auth.open(activity, 1, "https://login.test/authorize", "app.test:/cb", "s1")
        assertEquals("test.plain", shadowOf(activity).nextStartedActivity.`package`)
        controller.pause().stop().start().resume()
        assertTrue("split-screen stop/resume must not cancel a side-by-side browser wait", Host.answers.isEmpty())
        val returned = "app.test:/cb?code=secret&state=s1"
        controller.newIntent(intent(returned))
        assertEquals(listOf(returned), Host.urls)
        assertTrue(Host.answers.isEmpty())
        Auth.end(1)

        // Entering split-screen after a single-window stop also preserves the live browser wait.
        Host.urls.clear()
        activity.multiWindow = false
        Auth.open(activity, 2, "https://login.test/authorize", "app.test:/cb", "s2")
        assertNotNull(shadowOf(activity).nextStartedActivity)
        controller.pause().stop()
        activity.multiWindow = true
        controller.start().resume()
        assertTrue(Host.answers.isEmpty())
        val second = "app.test:/cb?code=second&state=s2"
        controller.newIntent(intent(second))
        assertEquals(listOf(second), Host.urls)
        Auth.end(2)

        // Single-window stop/resume still cancels an unanswered plain-browser wait.
        activity.multiWindow = false
        Auth.open(activity, 3, "https://login.test/authorize", "app.test:/cb", "s3")
        assertNotNull(shadowOf(activity).nextStartedActivity)
        controller.pause().stop().start().resume()
        assertEquals(listOf(3 to "cancelled"), Host.answers)
    }
}
