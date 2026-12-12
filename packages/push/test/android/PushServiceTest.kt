package exact.push

import android.content.Context
import dev.exact.canvas.LooperThread
import android.os.Looper
import com.google.firebase.messaging.RemoteMessage
import dev.exact.canvas.Exact
import dev.exact.canvas.Extensions
import dev.exact.canvas.Native
import dev.exact.canvas.Owner
import dev.exact.canvas.Setup
import exact.app.ExactExtensions
import org.json.JSONObject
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
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.ShadowViewRootImpl
import org.robolectric.util.ReflectionHelpers.callInstanceMethod
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], manifest = Config.NONE, shadows = [PushServiceTest.Session::class, PushServiceTest.Environment::class])
class PushServiceTest {
    @Implements(Native::class, isInAndroidSdk = false)
    class Session {
        companion object {
            var boots = 0
            var active = 1
            var asked = 0
            /** What happens elsewhere while the host is asked where a push's tap goes. */
            var asking: () -> Unit = {}
            val wakes = CopyOnWriteArrayList<JSONObject>()
            val expired = CopyOnWriteArrayList<String>()
            @JvmStatic @Implementation fun __staticInitializer__() {}
            @JvmStatic @Implementation fun start(width: Int, height: Int, scale: Float, dir: String, store: String, live: Boolean): Boolean { boots++; return true }
            @JvmStatic @Implementation fun fds() = IntArray(0)
            @JvmStatic @Implementation fun background(applying: Boolean) = -1.0
            @JvmStatic @Implementation fun dataActive(unshown: Boolean) = active
            @JvmStatic @Implementation fun underAgent(name: String) = false
            @JvmStatic @Implementation fun storeDrain(ms: Int) = true
            /** The location the tap opens, as the host's canonical form gives it: no fragment. */
            @JvmStatic @Implementation fun pushLocation(navigate: String): String {
                asked++
                asking()
                return navigate.substringBefore('#').trimEnd('?')
            }
            @JvmStatic @Implementation fun changed(topic: String) {
                if (topic.startsWith("exact-wake:")) wakes += JSONObject(topic.removePrefix("exact-wake:"))
                if (topic.startsWith("exact-wake-expired:")) expired += JSONObject(topic.removePrefix("exact-wake-expired:")).getString("id")
            }
        }
    }

    @Implements(android.system.Os::class)
    class Environment {
        companion object { @JvmStatic @Implementation fun environ(): Array<String> = emptyArray() }
    }

    private val app: Context get() = RuntimeEnvironment.getApplication()
    private val main get() = shadowOf(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor()

    @Before fun setup() {
        Session.boots = 0; Session.active = 1; Session.asked = 0; Session.asking = {}; Session.wakes.clear()
        Session.expired.clear()
        Exact.owner = null; Exact.reader = null; Exact.live = false; Exact.unshown = false
        setQuietPush(null)
        ExactExtensions.process(mapOf("push" to ::PushModule), atLoad = listOf("push"))
    }

    @After fun cleanup() {
        dev.exact.canvas.CallsPush.resetForTest()
        worker.shutdownNow()
        worker.awaitTermination(5, TimeUnit.SECONDS)
        Exact.owner?.let { owner ->
            val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }.get(owner) as LooperThread
            thread.quitSafely(); thread.join(5000)
        }
        Exact.owner = null; Exact.reader = null; Exact.live = false; Exact.unshown = false
        setQuietPush(null)
        Extensions.stopped(false)
        ExactExtensions.process()
    }

    private fun settle() = repeat(3) { main.idle(); Exact.owner?.ask {}; main.idle() }

    private fun completed(id: String) {
        Extensions.call(1, JSONObject().put("extension", "push").put("woke", id).put("outcome", "completed").toString())
        settle()
    }

    @Test fun aDataMessageBootsAHeadlessSessionAndRaisesPush() {
        // `quiet_push_when_shown` is for notification messages: a data message is raised though its location shows.
        setQuietPush(true)
        reader().shows("/urgencies")
        val service = Robolectric.buildService(PushService::class.java).get()
        val message = RemoteMessage.Builder("sender").setMessageId("panic-42")
            .addData("title", "Panic").addData("body", "{\"navigate\":\"/urgencies\"}").build()
        val delivery = worker.submit { service.onMessageReceived(message) }
        val limit = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (Session.wakes.isEmpty() && !delivery.isDone && System.nanoTime() < limit) {
            settle()
            Thread.sleep(50)
        }
        assertEquals("a data-only message must reach the app", 1, Session.wakes.size)
        val wake = Session.wakes.single()
        assertEquals(1, Session.boots)
        assertEquals("push", wake.getString("extension"))
        assertEquals("push", wake.getString("event"))
        val data = JSONObject(wake.getJSONArray("args").getJSONObject(0).getString("data"))
        assertEquals("Panic", data.getString("title"))
        assertFalse("FCM keeps custody until the handler ends", delivery.isDone)
        completed(wake.getString("id"))
        delivery.get(5, TimeUnit.SECONDS)
        main.idleFor(Duration.ofSeconds(10))
        settle()
        assertTrue("a completed message is not later expired", Session.expired.isEmpty())
    }

    @Test fun anExpoNotificationShownInFrontOpensItsNavigateOnTap() {
        val service = Robolectric.buildService(PushService::class.java).get()
        val manager = app.getSystemService(android.app.NotificationManager::class.java)
        for ((key, top) in listOf("experienceId" to null, "scopeKey" to null, "scopeKey" to "/top")) {
            val payload = android.os.Bundle().apply {
                putString("google.message_id", "expo-42")
                putString("gcm.n.e", "1")
                putString("gcm.n.title", "Alert")
                putString("gcm.n.body", "House 12")
                putString(key, "@owner/app")
                putString("body", """{"id":"alert-42","navigate":"/urgencies"}""")
                top?.let { putString("navigate", it) }
            }
            service.onMessageReceived(RemoteMessage(payload))
            val notification = shadowOf(manager).allNotifications.single()
            val tap = shadowOf(notification.contentIntent).savedIntent
            assertEquals(android.content.Intent.ACTION_VIEW, tap.action)
            assertEquals(top ?: "/urgencies", tap.dataString)
            assertEquals("dev.exact.app.Notify", tap.component?.className)
            manager.cancelAll()
        }
        assertTrue("a visible push raises no arrival event", Session.wakes.isEmpty())
        assertEquals(0, Session.boots)
    }

    @Test fun aRunningSessionIsReusedAndItsUnfinishedWakeExpires() {
        var ready = false
        dev.exact.canvas.ExtensionContext.session(app) { ready = it }
        settle()
        assertTrue(ready)
        Extensions.started()
        var endings = 0
        PushMessage(app, emptyMap()) { endings++ }.start()
        settle()
        assertEquals(1, Session.boots)
        assertEquals(1, Session.wakes.size)
        main.idleFor(Duration.ofMillis(9999))
        assertEquals(0, endings)
        main.idleFor(Duration.ofMillis(1))
        settle()
        assertEquals(1, endings)
        assertEquals(listOf(Session.wakes.single().getString("id")), Session.expired)
        completed(Session.wakes.single().getString("id"))
        assertEquals("late completion is ignored", 1, endings)
    }

    @Test fun expiryDuringBootDoesNotDeliverAfterTheDataModuleBecomesReady() {
        Session.active = 0
        var endings = 0
        PushMessage(app, mapOf("panic" to "42")) { endings++ }.start()
        settle()
        assertTrue(Session.wakes.isEmpty())
        main.idleFor(Duration.ofSeconds(10))
        assertEquals(1, endings)
        Session.active = 1
        main.idleFor(Duration.ofMillis(100))
        settle()
        assertTrue(Session.wakes.isEmpty())
    }

    @Test fun aMessageThatExpiredBeforeTheMainThreadRunsDoesNotBoot() {
        var endings = 0
        PushMessage(app, emptyMap()) { endings++ }.start()
        org.robolectric.shadows.ShadowSystemClock.advanceBy(Duration.ofSeconds(10))
        settle()
        assertEquals(1, endings)
        assertEquals(0, Session.boots)
        assertTrue(Session.wakes.isEmpty())
    }

    private fun notificationMessage(
        navigate: String? = null,
        expoKey: String? = null,
        expoBody: String? = null,
    ): RemoteMessage = RemoteMessage(android.os.Bundle().apply {
        putString("google.message_id", "quiet-1")
        putString("gcm.n.e", "1")
        putString("gcm.n.title", "New message")
        putString("gcm.n.body", "Hello")
        navigate?.let { putString("navigate", it) }
        expoKey?.let { putString(it, "@owner/app") }
        expoBody?.let { putString("body", it) }
    })

    /** The activity reading the host, shown with the focus in its window: Android's top resumed activity, or not. */
    private fun reader(top: Boolean = true): dev.exact.canvas.ExactActivity {
        val activity = Robolectric.buildActivity(dev.exact.canvas.ExactActivity::class.java).visible()
            .windowFocusChanged(true).get()
        val view = dev.exact.canvas.ExactView(activity, false) {}
        dev.exact.canvas.ExactActivity::class.java.getDeclaredField("view").apply { isAccessible = true }
            .set(activity, view)
        // In the activity's window, where its frames commit ([frame]); at no size, which starts no host.
        (activity.window.decorView as android.view.ViewGroup).addView(view, android.view.ViewGroup.LayoutParams(0, 0))
        activity.onTopResumedActivityChanged(top)
        activity.drawn(true)
        Exact.reader = java.lang.ref.WeakReference(activity)
        return activity
    }

    /** A frame of the visit at [location] reached the screen ([frame]). */
    private fun dev.exact.canvas.ExactActivity.shows(location: String) = apply { frame(location)() }

    /** The reader took a stream of the visit at [location], and its window drew it as `ViewRootImpl` runs a frame,
     * which Robolectric does not: pre-draw, the frame's commit callbacks taken, and the draw. The returned function
     * commits the frame, handing it to the compositor. */
    private fun dev.exact.canvas.ExactActivity.frame(location: String): () -> Unit {
        view.presents.ingested(0L, location)
        val observer = view.viewTreeObserver
        callInstanceMethod<Boolean>(observer, "dispatchOnPreDraw")
        val commits = callInstanceMethod<java.util.ArrayList<Runnable>?>(observer, "captureFrameCommitCallbacks")
        callInstanceMethod<Unit>(observer, "dispatchOnDraw")
        return { commits?.forEach(Runnable::run) }
    }

    /** The reader resumed, and with [drawn] its first frame since it started, or since a signed update moved its
     * assets, committed. The test makes no view whose frame would set these, so they are set directly. */
    private fun dev.exact.canvas.ExactActivity.drawn(drawn: Boolean) {
        for ((name, value) in listOf("nativeResumed" to true, "drawn" to drawn)) {
            dev.exact.canvas.ExactActivity::class.java.getDeclaredField(name).apply { isAccessible = true }.setBoolean(this, value)
        }
    }

    /** The focus given to or taken from the window whose root is [root]. */
    private fun focus(root: android.view.View, focused: Boolean) {
        Shadow.extract<ShadowViewRootImpl>(root.parent).callWindowFocusChanged(focused)
        main.idle()
    }

    /** The app's `quiet_push_when_shown`, as the process read it from the manifest ([Setup.environment]). */
    private fun setQuietPush(enabled: Boolean?) {
        Setup.quietPush = enabled == true
    }

    /** The push service as Firebase runs it, with the launcher its taps fall back to and the exact thread the
     * location is asked on. */
    private fun pushService(): PushService {
        val launcher = android.content.ComponentName(app.packageName, dev.exact.canvas.ExactActivity::class.java.name)
        shadowOf(app.packageManager).addActivityIfNotPresent(launcher)
        shadowOf(app.packageManager).addIntentFilterForActivity(
            launcher,
            android.content.IntentFilter(android.content.Intent.ACTION_MAIN).apply {
                addCategory(android.content.Intent.CATEGORY_LAUNCHER)
            },
        )
        dev.exact.canvas.ExtensionContext.session(app) {}
        settle()
        return Robolectric.buildService(PushService::class.java).get()
    }

    /** [message] as Firebase delivers it: on a thread of its own, which waits for the main thread's answer and the
     * host's. */
    private fun PushService.receive(message: RemoteMessage) {
        val delivery = worker.submit { onMessageReceived(message) }
        val limit = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (true) {
            main.idle()
            try { delivery.get(10, TimeUnit.MILLISECONDS); return } catch (e: java.util.concurrent.TimeoutException) {
                if (System.nanoTime() > limit) throw e
            }
        }
    }

    /** The notifications posted since the last call. */
    private fun posted(): Int {
        val manager = app.getSystemService(android.app.NotificationManager::class.java)
        return shadowOf(manager).allNotifications.size.also { manager.cancelAll() }
    }

    @Test fun quietPushWhenShownSuppressesOnlyThePushTheVisitInUseShows() {
        val service = pushService()
        val activity = reader().shows("/conversations/c1?tab=1")
        val decor = activity.window.decorView

        // Without the opt-in, or with it false, a push the visit shows is posted.
        for (optIn in listOf(null, false)) {
            setQuietPush(optIn)
            service.receive(notificationMessage(navigate = "/conversations/c1?tab=1"))
            assertEquals("opt-in $optIn posts", 1, posted())
        }

        // With it, a push whose tap opens the visit in use is not posted: top-level or Expo's `body.navigate`.
        setQuietPush(true)
        service.receive(notificationMessage(navigate = "/conversations/c1?tab=1"))
        service.receive(notificationMessage(navigate = "/conversations/c1?tab=1#msg-9"))
        service.receive(notificationMessage(expoKey = "experienceId", expoBody = """{"navigate":"/conversations/c1?tab=1"}"""))
        assertEquals(0, posted())

        // Until the reader's frame of this start or generation commits, the screen shows an earlier one: posted.
        activity.drawn(false)
        service.receive(notificationMessage(navigate = "/conversations/c1?tab=1"))
        assertEquals(1, posted())
        activity.drawn(true)

        // A dialog of the app's own, such as a date picker, or a menu over it takes the focus and leaves the visit
        // in use.
        val dialog = android.app.Dialog(activity).apply { show() }
        val menu = android.widget.PopupWindow(android.view.View(activity), 10, 10, true)
        menu.showAtLocation(dialog.window!!.decorView, android.view.Gravity.NO_GRAVITY, 0, 0)
        focus(decor, false)
        for (root in listOf(dialog.window!!.decorView, menu.contentView.rootView)) {
            focus(root, true)
            service.receive(notificationMessage(navigate = "/conversations/c1?tab=1"))
            assertEquals(0, posted())
            focus(root, false)
        }
        // The notification shade takes the focus from every window of the app, which stays the top resumed one.
        service.receive(notificationMessage(navigate = "/conversations/c1?tab=1"))
        assertEquals(1, posted())
        menu.dismiss()
        dialog.dismiss()
        // So does a window of this process apart from the reader: a service's overlay, or another activity.
        val overlay = android.view.View(app)
        val windows = app.getSystemService(android.view.WindowManager::class.java)
        windows.addView(overlay, android.view.WindowManager.LayoutParams(android.view.WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY))
        val other = Robolectric.buildActivity(android.app.Activity::class.java).setup().get().window.decorView
        for (root in listOf(overlay, other)) {
            focus(root, true)
            service.receive(notificationMessage(navigate = "/conversations/c1?tab=1"))
            assertEquals(1, posted())
            focus(root, false)
        }
        windows.removeView(overlay)
        focus(decor, true)

        // With owner=0 the host runs on the main thread, and is asked there.
        val owner = Exact.owner
        Exact.owner = null
        try {
            service.receive(notificationMessage(navigate = "/conversations/c1?tab=1"))
            assertEquals(0, posted())
            service.receive(notificationMessage(navigate = "/conversations/c2"))
            assertEquals(1, posted())
        } finally { Exact.owner = owner }

        // Another location, no location, or another sender's `body` is posted.
        for (message in listOf(
            notificationMessage(navigate = "/conversations/c2"),
            notificationMessage(navigate = "/conversations/c1"),
            notificationMessage(navigate = "/conversations/c1?tab=2"),
            notificationMessage(navigate = null),
            notificationMessage(expoBody = """{"navigate":"/conversations/c1?tab=1"}"""),
        )) {
            service.receive(message)
            assertEquals(1, posted())
        }

        // An activity that is not the one in use (another app's window, the other side of a split screen) or none
        // (a headless session) quiets nothing.
        for (setup in listOf({ reader(top = false) }, { Exact.reader = null })) {
            setup()
            service.receive(notificationMessage(navigate = "/conversations/c1?tab=1"))
            assertEquals(1, posted())
        }
    }

    /** A push is compared with the visit in the frame on screen, not with one the window has drawn since: until
     * RenderThread hands that frame to the compositor, the screen shows the last one (LLP 1133.004 §9 P5). */
    @Test fun aPushIsComparedWithTheFrameOnScreen() {
        val service = pushService()
        setQuietPush(true)
        val commit = reader().shows("/conversations/c1").frame("/conversations/c2")
        service.receive(notificationMessage(navigate = "/conversations/c2"))
        assertEquals(1, posted())
        service.receive(notificationMessage(navigate = "/conversations/c1"))
        assertEquals(0, posted())
        commit()
        service.receive(notificationMessage(navigate = "/conversations/c2"))
        assertEquals(0, posted())
        service.receive(notificationMessage(navigate = "/conversations/c1"))
        assertEquals(1, posted())
    }

    /** The location is asked where the host runs first, and the visit on the main thread after it: a conversation the
     * person opens while the host answers is the one compared (LLP 1133.004 §9 P5). */
    @Test fun aVisitOpenedWhileTheHostAnswersIsTheOneCompared() {
        val service = pushService()
        setQuietPush(true)
        val activity = reader().shows("/conversations/c1")
        val main = android.os.Handler(Looper.getMainLooper())
        Session.asking = { main.post { activity.shows("/conversations/c2") } }
        service.receive(notificationMessage(navigate = "/conversations/c1"))
        assertEquals(1, posted())
        assertEquals("/conversations/c2", activity.view.shownVisit)
        Session.asking = {}
        service.receive(notificationMessage(navigate = "/conversations/c2"))
        assertEquals(0, posted())
    }

    /** A question the exact thread does not answer within the wait gets no location, so the push is posted, and is
     * withdrawn: the thread does not run it once it resumes. */
    @Test fun aQuestionTheExactThreadLeavesUnansweredIsWithdrawn() {
        val service = pushService()
        reader().shows("/conversations/c1")
        setQuietPush(true)
        val owner = Exact.owner!!
        val stalled = java.util.concurrent.CountDownLatch(1)
        owner.tell { stalled.await() }
        try {
            // A wait of no time expires the moment the question is queued behind the stalled job.
            assertEquals("", owner.askWithin(0, "") { Native.pushLocation("/conversations/c1") })
        } finally {
            stalled.countDown()
        }
        settle()
        assertEquals(0, Session.asked)
        service.receive(notificationMessage(navigate = "/conversations/c1"))
        assertEquals(0, posted())
        assertEquals(1, Session.asked)
    }

    @Test fun exactCallDataMessageRoutesToCallsCarrierWhenCallsPushGranted() {
        var deliveredId: String? = null
        dev.exact.canvas.CallsPush.grantedOverrideForTest = true
        dev.exact.canvas.CallsPush.carrierForTest = object : dev.exact.canvas.CallsPushCarrier {
            override fun deliverPush(app: Context, data: Map<String, String>, settled: () -> Unit) {
                deliveredId = dev.exact.canvas.CallsPush.parsePayload(data)?.id
                settled()
            }
            override fun notificationAction(app: Context, id: String, action: String) {}
            override fun onActivityResumed(app: Context) {}
        }
        val service = Robolectric.buildService(PushService::class.java).get()
        val message = RemoteMessage.Builder("sender").setMessageId("call-99")
            .addData("exact-call", """{"id":"call-99","handle":"+15555550100"}""")
            .build()
        val delivery = worker.submit { service.onMessageReceived(message) }
        delivery.get(5, TimeUnit.SECONDS)
        assertEquals("call-99", deliveredId)
        assertTrue("exact-call must not also fire generic push wake", Session.wakes.isEmpty())
    }
}
