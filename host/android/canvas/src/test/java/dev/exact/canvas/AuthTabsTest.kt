package dev.exact.canvas

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.content.pm.ApplicationInfo
import android.content.pm.ResolveInfo
import android.content.pm.ServiceInfo
import android.net.Uri
import android.os.Bundle
import android.os.Looper
import androidx.browser.customtabs.CustomTabsCallback
import androidx.browser.customtabs.CustomTabsClient
import androidx.browser.customtabs.CustomTabsIntent
import androidx.browser.customtabs.CustomTabsService
import androidx.browser.customtabs.CustomTabsServiceConnection
import androidx.browser.customtabs.CustomTabsSessionToken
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
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** A fallback Custom Tab (a custom-scheme callback, a browser without Auth Tab) and the session bound before it opens
 * (LLP 1069.006 D5a). [AuthTest] covers the rest of the wait; its browsers refuse the bind. Reports arrive in the
 * order Chrome sends them. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE, shadows = [AuthTest.Host::class, AuthTest.Environment::class])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class AuthTabsTest {
    /** The browser's Custom Tabs service: it keeps each session it accepts, through which the test reports the tab. */
    class Tabs : CustomTabsService() {
        val sessions = ArrayList<CustomTabsSessionToken>()
        var accepts = true
        /** Holds each newSession call until counted down: a browser that stalls. */
        var stall: CountDownLatch? = null
        var warmups = 0
        override fun warmup(flags: Long): Boolean { warmups++; return true }
        override fun newSession(sessionToken: CustomTabsSessionToken): Boolean {
            stall?.let { assertTrue(it.await(10, TimeUnit.SECONDS)) }
            if (accepts) sessions += sessionToken
            return accepts
        }
        override fun mayLaunchUrl(sessionToken: CustomTabsSessionToken, url: Uri?, extras: Bundle?, otherLikelyBundles: List<Bundle>?) = false
        override fun extraCommand(commandName: String, args: Bundle?): Bundle? = null
        override fun updateVisuals(sessionToken: CustomTabsSessionToken, bundle: Bundle?) = false
        override fun requestPostMessageChannel(sessionToken: CustomTabsSessionToken, postMessageOrigin: Uri) = false
        override fun postMessage(sessionToken: CustomTabsSessionToken, message: String, extras: Bundle?) = RESULT_FAILURE_DISALLOWED
        override fun validateRelationship(sessionToken: CustomTabsSessionToken, relation: Int, origin: Uri, extras: Bundle?) = false
        override fun receiveFile(sessionToken: CustomTabsSessionToken, uri: Uri, purpose: Int, extras: Bundle?) = false
    }

    /** A browser whose service takes the bind and never connects. */
    @Implements(CustomTabsClient::class, isInAndroidSdk = false)
    class Stalled {
        companion object {
            @JvmStatic @Implementation
            fun bindCustomTabsService(context: Context, packageName: String?, connection: CustomTabsServiceConnection) = true
        }
    }

    /** A system that refuses the package query asking whether the browser has an Auth Tab. */
    @Implements(CustomTabsClient::class, isInAndroidSdk = false)
    class Refused {
        companion object {
            @JvmStatic @Implementation
            fun isAuthTabSupported(context: Context, packageName: String): Boolean = throw SecurityException("not visible")
        }
    }

    private val tabs = Tabs()
    private fun intent(url: String? = null) = Intent(Intent.ACTION_VIEW, url?.let(Uri::parse))
        .putExtra("owner", "0").putExtra("asyncboot", "0").putExtra("splashfade", "1").putExtra("warmlaunch", "0")
    private var controller = Robolectric.buildActivity(AuthTest.Reader::class.java, intent())
    private val activity get() = controller.get()
    private val app get() = shadowOf(RuntimeEnvironment.getApplication())
    private val callback = "app.test:/cb?code=secret&state=s1"

    @Before fun setup() {
        AuthTest.Host.urls.clear(); AuthTest.Host.answers.clear(); AuthTest.Host.opened.clear()
        AuthTest.Host.calls.clear(); AuthTest.Host.pending.set(null); AuthTest.Environment.values.clear()
        Exact.owner = null; Exact.reader = null; Exact.live = true
        val manager = shadowOf(activity.packageManager)
        val info = activity.packageManager.getApplicationInfo(activity.packageName, 0)
        info.metaData = Bundle().apply { putString("dev.exact.auth.callbacks", "[\"app.test:/cb\"]") }
        manager.addPackage(android.content.pm.PackageInfo().apply { packageName = activity.packageName; applicationInfo = info })
        for (scheme in listOf("https", "http")) {
            manager.addResolveInfoForIntent(Intent(Intent.ACTION_VIEW, Uri.parse("$scheme://")), ResolveInfo().apply {
                isDefault = true
                filter = IntentFilter(Intent.ACTION_VIEW).apply {
                    addCategory(Intent.CATEGORY_BROWSABLE); addCategory(Intent.CATEGORY_DEFAULT); addDataScheme(scheme)
                }
                activityInfo = ActivityInfo().apply {
                    packageName = BROWSER; name = "Browser"
                    applicationInfo = ApplicationInfo().apply { packageName = BROWSER }
                }
            })
        }
        val service = Intent(SystemBrowser.SERVICE).setPackage(BROWSER)
        manager.addResolveInfoForIntent(service, ResolveInfo().apply { serviceInfo = ServiceInfo().apply { packageName = BROWSER; name = "Tabs" } })
        app.setComponentNameAndServiceForBindServiceForIntent(service, ComponentName(BROWSER, "Tabs"), tabs.onBind(service))
        controller.create().start().resume()
    }

    @After fun finish() {
        tabs.stall?.countDown()
        (1..2).forEach { Auth.end(it) }
        if (!activity.isDestroyed) controller.pause().stop().destroy()
        Exact.live = false
    }

    private fun idle() = shadowOf(Looper.getMainLooper()).idle()
    private fun idleFor(ms: Long) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ms))

    /** Runs the connection, the session request on its thread, and what that request posts back. */
    private fun settle() {
        idle()
        Auth.sessions.submit {}.get(10, TimeUnit.SECONDS)
        idle()
    }

    /** The browser's report on the session the tab was opened with, delivered as AndroidX delivers it. */
    private fun report(event: Int) {
        tabs.sessions.single().callback!!.onNavigationEvent(event, null)
        idle()
    }

    /** Chrome's minimizing: the tab hidden, then the session told (`CustomTabMinimizationManager`). */
    private fun minimize() {
        report(CustomTabsCallback.TAB_HIDDEN)
        tabs.sessions.single().callback!!.onMinimized(Bundle())
        idle()
    }

    /** Chrome's restoring: the tab shown, then the session told. */
    private fun restore() {
        report(CustomTabsCallback.TAB_SHOWN)
        tabs.sessions.single().callback!!.onUnminimized(Bundle())
        idle()
    }

    private fun open() {
        Auth.open(activity, 1, AUTHORIZE, "app.test:/cb", "s1")
        settle()
        assertNotNull(shadowOf(activity).nextStartedActivity)
    }

    @Test fun theTabOpensOnceItsSessionIsBoundAndCarriesOnlyThatSession() {
        Auth.open(activity, 1, AUTHORIZE, "app.test:/cb", "s1")
        assertNull(shadowOf(activity).nextStartedActivity)
        assertTrue(AuthTest.Host.opened.isEmpty())
        settle()
        val opened = shadowOf(activity).nextStartedActivity
        assertEquals(BROWSER, opened.`package`)
        assertEquals(AUTHORIZE, opened.dataString)
        assertEquals(tabs.sessions.single(), CustomTabsSessionToken.getSessionTokenFromIntent(opened))
        assertFalse(opened.hasExtra(CustomTabsIntent.EXTRA_ENABLE_INSTANT_APPS))
        assertEquals(1, tabs.warmups)
        assertEquals(listOf(1), AuthTest.Host.opened)
        assertEquals(1, app.boundServiceConnections.size)
    }

    @Test fun anHttpsCallbackOpensAPlainBrowserWithoutBinding() {
        Auth.open(activity, 1, AUTHORIZE, "https://app.test/cb", "s1")
        val opened = shadowOf(activity).nextStartedActivity
        assertEquals(BROWSER, opened.`package`)
        assertFalse(opened.hasExtra(SystemBrowser.SESSION))
        assertTrue(app.boundServiceConnections.isEmpty())
        assertTrue(app.unboundServiceConnections.isEmpty())
    }

    @Test fun aTabClosedBeforeOnStopSettlesOnceItIsNotMinimizing() {
        open()
        // The opening tab is translucent: the activity under it pauses and does not stop.
        controller.pause()
        report(CustomTabsCallback.TAB_SHOWN)
        controller.resume()
        idle()
        assertTrue(AuthTest.Host.answers.isEmpty())
        // The closed tab stops after the activity in front of it resumes.
        report(CustomTabsCallback.TAB_HIDDEN)
        idleFor(MINIMIZING_MS - 1)
        assertTrue(AuthTest.Host.answers.isEmpty())
        idleFor(1)
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
        assertTrue(app.boundServiceConnections.isEmpty())
        assertEquals(1, app.unboundServiceConnections.size)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
    }

    @Test fun aTabHiddenWithoutBeingShownSettlesToo() {
        open()
        controller.pause().resume()
        idle()
        report(CustomTabsCallback.TAB_HIDDEN)
        idleFor(MINIMIZING_MS)
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
    }

    @Test fun aTabHiddenBeforeTheActivityReturnsSettlesAfterItsResume() {
        open()
        controller.pause()
        report(CustomTabsCallback.TAB_SHOWN)
        report(CustomTabsCallback.TAB_HIDDEN)
        assertTrue(AuthTest.Host.answers.isEmpty())
        controller.resume()
        idleFor(MINIMIZING_MS)
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
    }

    /** No report, no answer: a browser that has said nothing may have its tab open beside the activity. */
    @Test fun aTabClosedBeforeItsBrowserReportsItWaitsForAReturnAfterOnStop() {
        open()
        controller.pause().resume()
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(9))
        assertTrue(AuthTest.Host.answers.isEmpty())
        controller.pause().stop().start().resume()
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
    }

    @Test fun aTabHiddenBehindAnotherAppKeepsTheWait() {
        open()
        controller.pause()
        report(CustomTabsCallback.TAB_SHOWN)
        // Home, or another app over the task, stops the tab and the activity under it.
        controller.stop()
        report(CustomTabsCallback.TAB_HIDDEN)
        report(CustomTabsCallback.TAB_SHOWN)
        idleFor(MINIMIZING_MS)
        assertTrue(AuthTest.Host.answers.isEmpty())
        controller.newIntent(intent(callback)).start().resume()
        report(CustomTabsCallback.TAB_HIDDEN)
        idleFor(MINIMIZING_MS)
        assertEquals(listOf(callback), AuthTest.Host.urls)
        assertTrue(AuthTest.Host.answers.isEmpty())
    }

    @Test fun aMinimizedTabKeepsTheWaitThoughItsHiddenReportReachesTheActivityFirst() {
        open()
        controller.pause()
        report(CustomTabsCallback.TAB_SHOWN)
        controller.stop()
        // Minimizing brings the activity back before the browser's reports arrive.
        controller.start().resume()
        idle()
        assertTrue(AuthTest.Host.answers.isEmpty())
        report(CustomTabsCallback.TAB_HIDDEN)
        idleFor(MINIMIZING_MS / 2)
        tabs.sessions.single().callback!!.onMinimized(Bundle())
        idleFor(MINIMIZING_MS)
        assertTrue(AuthTest.Host.answers.isEmpty())
        // In picture-in-picture, Chrome shows and hides the tab as its activity restarts there (a screen locked and
        // unlocked), and the activity beside it stops and returns.
        controller.pause().stop()
        report(CustomTabsCallback.TAB_SHOWN)
        report(CustomTabsCallback.TAB_HIDDEN)
        controller.start().resume()
        report(CustomTabsCallback.TAB_SHOWN)
        idleFor(MINIMIZING_MS)
        assertTrue(AuthTest.Host.answers.isEmpty())
        controller.newIntent(intent(callback))
        assertEquals(listOf(callback), AuthTest.Host.urls)
        assertTrue(AuthTest.Host.answers.isEmpty())
    }

    @Test fun aRestoredTabMinimizedAgainKeepsTheWaitAndClosedEndsIt() {
        open()
        controller.pause()
        report(CustomTabsCallback.TAB_SHOWN)
        controller.stop().start().resume()
        minimize()
        restore()
        // The restored tab covers the activity, and minimizing it again brings the activity back before the reports.
        controller.pause().stop().start().resume()
        idle()
        minimize()
        idleFor(MINIMIZING_MS)
        assertTrue(AuthTest.Host.answers.isEmpty())
        restore()
        controller.pause().stop().start().resume()
        idle()
        assertTrue(AuthTest.Host.answers.isEmpty())
        report(CustomTabsCallback.TAB_HIDDEN)
        idleFor(MINIMIZING_MS)
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
    }

    @Test fun aCallbackWinsOverTheTabCloseItCauses() {
        open()
        controller.pause()
        report(CustomTabsCallback.TAB_SHOWN)
        // singleTask: the callback clears the tab above the activity, which then reports it hidden.
        controller.newIntent(intent(callback)).resume()
        report(CustomTabsCallback.TAB_HIDDEN)
        idleFor(MINIMIZING_MS)
        assertEquals(listOf(callback), AuthTest.Host.urls)
        assertTrue(AuthTest.Host.answers.isEmpty())
        assertEquals(1, app.unboundServiceConnections.size)
    }

    @Test fun aCallbackArrivingAfterTheCloseIsReportedStillWins() {
        open()
        controller.pause()
        report(CustomTabsCallback.TAB_SHOWN)
        controller.resume()
        idle()
        report(CustomTabsCallback.TAB_HIDDEN)
        controller.newIntent(intent(callback))
        idleFor(MINIMIZING_MS)
        assertEquals(listOf(callback), AuthTest.Host.urls)
        assertTrue(AuthTest.Host.answers.isEmpty())
    }

    @Test fun aStaleCallbackKeepsTheWaitAndLeavesItsCloseToTheReturnAfterOnStop() {
        open()
        controller.pause()
        report(CustomTabsCallback.TAB_SHOWN)
        controller.newIntent(intent("app.test:/cb?code=old&state=stale")).resume()
        report(CustomTabsCallback.TAB_HIDDEN)
        idleFor(MINIMIZING_MS)
        assertTrue(AuthTest.Host.urls.isEmpty())
        assertTrue(AuthTest.Host.answers.isEmpty())
        controller.pause().stop().start().resume()
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
    }

    /** Without a session the tab opens at once, and only a return after onStop ends the wait. */
    private fun assertOpensWithoutASession() {
        Auth.open(activity, 1, AUTHORIZE, "app.test:/cb", "s1")
        settle()
        val opened = shadowOf(activity).nextStartedActivity
        assertEquals(BROWSER, opened.`package`)
        assertTrue(opened.hasExtra(SystemBrowser.SESSION))
        assertNull(opened.extras!!.getBinder(SystemBrowser.SESSION))
        assertEquals(listOf(1), AuthTest.Host.opened)
        assertTrue(app.boundServiceConnections.isEmpty())
        assertEquals(1, app.unboundServiceConnections.size)
        controller.pause().resume()
        idle()
        assertTrue(AuthTest.Host.answers.isEmpty())
        controller.pause().stop().start().resume()
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
    }

    @Test fun aRefusedBindOpensTheTabWithoutASession() {
        app.declareActionUnbindable(SystemBrowser.SERVICE)
        assertOpensWithoutASession()
    }

    @Test fun aForbiddenBindOpensTheTabWithoutASession() {
        app.setThrowInBindService(SecurityException("not allowed"))
        assertOpensWithoutASession()
    }

    @Test fun aRefusedSessionOpensTheTabWithoutOne() {
        tabs.accepts = false
        assertOpensWithoutASession()
    }

    @Test fun aNullBindingOpensTheTabWithoutASession() {
        Auth.open(activity, 1, AUTHORIZE, "app.test:/cb", "s1")
        app.boundServiceConnections.single().onNullBinding(ComponentName(BROWSER, "Tabs"))
        assertNotNull(shadowOf(activity).nextStartedActivity)
        settle()
        assertTrue(tabs.sessions.isEmpty())
        assertNull(shadowOf(activity).nextStartedActivity)
        assertEquals(listOf(1), AuthTest.Host.opened)
    }

    @Test @Config(shadows = [Stalled::class])
    fun aStalledBindOpensTheTabWithoutASessionAfterItsBound() {
        Auth.open(activity, 1, AUTHORIZE, "app.test:/cb", "s1")
        idleFor(BIND_MS - 1)
        assertNull(shadowOf(activity).nextStartedActivity)
        assertTrue(AuthTest.Host.opened.isEmpty())
        idleFor(1)
        val opened = shadowOf(activity).nextStartedActivity
        assertEquals(BROWSER, opened.`package`)
        assertNull(opened.extras!!.getBinder(SystemBrowser.SESSION))
        assertEquals(listOf(1), AuthTest.Host.opened)
        assertEquals(1, app.unboundServiceConnections.size)
    }

    @Test fun aStalledSessionOpensTheTabWithoutItAtTheBindsBound() {
        val stall = CountDownLatch(1).also { tabs.stall = it }
        Auth.open(activity, 1, AUTHORIZE, "app.test:/cb", "s1")
        idleFor(BIND_MS - 1)
        assertNull(shadowOf(activity).nextStartedActivity)
        idleFor(1)
        val opened = shadowOf(activity).nextStartedActivity
        assertNull(opened.extras!!.getBinder(SystemBrowser.SESSION))
        assertEquals(1, app.unboundServiceConnections.size)
        // The browser answers late: its session opens nothing more.
        stall.countDown()
        settle()
        assertEquals(1, tabs.sessions.size)
        assertNull(shadowOf(activity).nextStartedActivity)
        assertEquals(listOf(1), AuthTest.Host.opened)
        assertTrue(AuthTest.Host.answers.isEmpty())
    }

    @Test @Config(shadows = [Refused::class])
    fun aBrowserQueryTheSystemRefusesFailsTheWait() {
        Auth.open(activity, 1, AUTHORIZE, "app.test:/cb", "s1")
        idle()
        assertNull(shadowOf(activity).nextStartedActivity)
        assertEquals(listOf(1 to "failed"), AuthTest.Host.answers)
        assertTrue(app.boundServiceConnections.isEmpty())
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertEquals(listOf(1 to "failed"), AuthTest.Host.answers)
    }

    @Test fun anEndedWaitOpensNothingAndUnbinds() {
        Auth.open(activity, 1, AUTHORIZE, "app.test:/cb", "s1")
        Auth.end(1)
        settle()
        assertNull(shadowOf(activity).nextStartedActivity)
        assertTrue(tabs.sessions.isEmpty())
        assertTrue(AuthTest.Host.opened.isEmpty())
        assertTrue(AuthTest.Host.answers.isEmpty())
        assertEquals(1, app.unboundServiceConnections.size)
        // A wait opened again under the same id binds afresh; the first bind's connection opens nothing.
        Auth.open(activity, 2, AUTHORIZE, "app.test:/cb", "s1")
        Auth.open(activity, 2, AUTHORIZE, "app.test:/cb", "s2")
        settle()
        assertNotNull(shadowOf(activity).nextStartedActivity)
        assertNull(shadowOf(activity).nextStartedActivity)
        assertEquals(1, tabs.sessions.size)
        assertEquals(listOf(2), AuthTest.Host.opened)
    }

    @Test fun aFinishingActivityCancelsTheLaunchThatWaitedForTheSession() {
        Auth.open(activity, 1, AUTHORIZE, "app.test:/cb", "s1")
        activity.finish()
        settle()
        assertNull(shadowOf(activity).nextStartedActivity)
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
        assertTrue(AuthTest.Host.opened.isEmpty())
        assertEquals(1, app.unboundServiceConnections.size)
    }

    @Test fun aBrowserThatGoesAwayLeavesTheCloseToTheReturnAfterOnStop() {
        open()
        controller.pause()
        report(CustomTabsCallback.TAB_SHOWN)
        controller.stop()
        app.boundServiceConnections.single().onServiceDisconnected(ComponentName(BROWSER, "Tabs"))
        assertEquals(1, app.unboundServiceConnections.size)
        assertTrue(AuthTest.Host.answers.isEmpty())
        controller.start().resume()
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
    }

    @Test fun aBrowserThatGoesAwayAfterTheActivityReturnedEndsTheWait() {
        open()
        controller.pause()
        report(CustomTabsCallback.TAB_SHOWN)
        controller.stop().start().resume()
        idle()
        assertTrue(AuthTest.Host.answers.isEmpty())
        app.boundServiceConnections.single().onServiceDisconnected(ComponentName(BROWSER, "Tabs"))
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
    }

    @Test fun aBrowserThatGoesAwayDuringTheMinimizingWindowEndsTheWait() {
        open()
        controller.pause()
        report(CustomTabsCallback.TAB_SHOWN)
        controller.resume()
        idle()
        report(CustomTabsCallback.TAB_HIDDEN)
        idleFor(MINIMIZING_MS / 2)
        assertTrue(AuthTest.Host.answers.isEmpty())
        app.boundServiceConnections.single().onServiceDisconnected(ComponentName(BROWSER, "Tabs"))
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
        assertEquals(1, app.unboundServiceConnections.size)
        idleFor(MINIMIZING_MS)
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
    }

    @Test fun aTabShownAgainCancelsThePendingHideTimer() {
        open()
        controller.pause()
        report(CustomTabsCallback.TAB_SHOWN)
        controller.resume()
        idle()
        report(CustomTabsCallback.TAB_HIDDEN)
        idleFor(MINIMIZING_MS - 100)
        report(CustomTabsCallback.TAB_SHOWN)
        // A later hide while the activity is stopped (Home or another app) must not inherit the old timer.
        controller.pause().stop()
        report(CustomTabsCallback.TAB_HIDDEN)
        idleFor(MINIMIZING_MS)
        assertTrue(AuthTest.Host.answers.isEmpty())
        controller.newIntent(intent(callback)).start().resume()
        assertEquals(listOf(callback), AuthTest.Host.urls)
        assertTrue(AuthTest.Host.answers.isEmpty())
    }

    @Test @Config(shadows = [Stalled::class])
    fun aBindWaitCountsTowardTheTenMinuteBound() {
        Auth.open(activity, 1, AUTHORIZE, "app.test:/cb", "s1")
        idleFor(BIND_MS)
        assertNotNull(shadowOf(activity).nextStartedActivity)
        assertEquals(listOf(1), AuthTest.Host.opened)
        idleFor(BOUND_MS - BIND_MS - 1)
        assertTrue(AuthTest.Host.answers.isEmpty())
        idleFor(1)
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
    }

    @Test fun anOverdueWaitCancelsBeforeLaunchWhenItsSessionConnects() {
        val stall = CountDownLatch(1).also { tabs.stall = it }
        Auth.open(activity, 1, AUTHORIZE, "app.test:/cb", "s1")
        // Deep sleep passes the ten-minute bound before the session thread replies or the handler's bind delay fires.
        ShadowSystemClock.advanceBy(Duration.ofMinutes(10))
        stall.countDown()
        settle()
        assertNull(shadowOf(activity).nextStartedActivity)
        assertTrue(AuthTest.Host.opened.isEmpty())
        assertEquals(listOf(1 to "cancelled"), AuthTest.Host.answers)
        assertEquals(1, app.unboundServiceConnections.size)
    }

    private companion object {
        const val BROWSER = "test.browser"
        const val AUTHORIZE = "https://login.test/authorize"
        /** Auth's own bounds. */
        const val BOUND_MS = 10 * 60 * 1000L
        const val BIND_MS = 1000L
        const val MINIMIZING_MS = 500L
    }
}
