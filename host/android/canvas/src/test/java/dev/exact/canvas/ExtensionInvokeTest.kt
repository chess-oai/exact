package dev.exact.canvas

import android.app.Activity
import android.view.Surface
import java.util.concurrent.Executors
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadow.api.Shadow

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE,
    shadows = [ExtensionInvokeTest.OwnerThread::class, ExtensionInvokeTest.Host::class])
class ExtensionInvokeTest {
    /** Exact's dispatch runs against an owner thread without starting the native renderer. */
    @Implements(Owner::class, isInAndroidSdk = false)
    class OwnerThread : AutoCloseable {
        private val thread = Executors.newSingleThreadExecutor()
        val queued = ArrayDeque<() -> Unit>()
        @Implementation fun call(f: () -> Unit) { queued.addLast(f) }
        @Implementation fun drainStore(ms: Long) = false
        var publications = 0
            private set
        @Implementation fun __constructor__(hwbuf: Boolean, fast: Boolean, priority: Int, intent: (String) -> String?) {}
        @Implementation fun <T> sync(publish: Boolean, f: () -> T): T = thread.submit<T> {
            while (queued.isNotEmpty()) queued.removeFirst()()
            val answer = f()
            if (publish) publications++
            answer
        }.get()
        override fun close() { thread.shutdownNow() }
    }

    @Implements(Native::class, isInAndroidSdk = false)
    class Host {
        companion object {
            private val host = ThreadLocal<String>()
            val visibility = ArrayList<Boolean>()
            val eligibility = ArrayList<Boolean>()
            @JvmStatic @Implementation fun hidden(hidden: Boolean, eligible: Boolean) { visibility.add(hidden); eligibility.add(eligible) }
            var invokeAvailable = true
            var received: String? = null
            var onChanged: (String) -> Unit = {}
            var requireHostThread = false
            val answered = ArrayList<Pair<Int, String?>>()
            val refused = ArrayList<Triple<Int, String, String?>>()
            val pictures = ArrayList<Triple<Int, android.graphics.Bitmap?, String?>>()
            fun start() { host.set("running") }
            fun stop() { host.remove(); received = null; requireHostThread = false }
            @JvmStatic @Implementation fun __staticInitializer__() {}
            @JvmStatic @Implementation fun changed(topic: String) = onChanged(topic)
            @JvmStatic @Implementation fun answer(id: Int, value: String?) {
                if (requireHostThread && host.get() == null) return
                answered += id to value
            }
            @JvmStatic @Implementation fun refuseModule(id: Int, error: String, message: String?) {
                if (requireHostThread && host.get() == null) return
                refused += Triple(id, error, message)
            }
            @JvmStatic @Implementation fun picture(
                id: Int,
                bitmap: android.graphics.Bitmap?,
                naturalWidth: Int,
                naturalHeight: Int,
                error: String?,
            ) {
                if (requireHostThread && host.get() == null) return
                pictures += Triple(id, bitmap, error)
            }
            @JvmStatic @Implementation fun underAgent(name: String) = false
            @JvmStatic @Implementation fun appFile(path: String): String? = null
            @JvmStatic @Implementation fun invoke(body: String): Int {
                if (!invokeAvailable) throw UnsatisfiedLinkError("Native.invoke")
                if (host.get() == null) return -1
                received = body
                return 37
            }
        }
    }

    private fun withOwner(run: (Owner, OwnerThread) -> Unit) {
        val owner = Owner(false, false, 0) { null }
        Shadow.extract<OwnerThread>(owner).use { run(owner, it) }
    }

    @Test fun hidingReachesTheHostBeforeReturningEvenWhenTheStoreWaitExpires() {
        withOwner { owner, thread ->
            Exact.owner = owner
            Host.visibility.clear()
            try {
                Exact.hidden(true)
                assertFalse(Exact.drainStore(0))
                assertEquals(listOf(true), Host.visibility)
                assertTrue("no freeze remains queued after stop", thread.queued.isEmpty())
                Exact.hidden(false)
                assertEquals(listOf(true, false), Host.visibility)
                assertEquals(2, thread.publications)
            } finally { Exact.owner = null; Host.visibility.clear() }
        }
    }

    @Test fun aMissingNativeEntryCanBeAnsweredAsNoSessionOnEitherThread() {
        withOwner { owner, _ ->
            Exact.owner = null
            Host.invokeAvailable = false
            try {
                assertThrows(UnsatisfiedLinkError::class.java) { Exact.invoke("main-thread host") }
                Exact.owner = owner
                assertEquals(-1, Exact.invoke("owner-thread host"))
            } finally {
                Host.invokeAvailable = true
                Exact.owner = null
            }
        }
    }

    @Test fun invokeReachesTheOwnerAndPublishesTheHandlersChanges() {
        withOwner { owner, thread ->
            Exact.owner = owner
            try {
                owner.sync(publish = false) { Host.start() }
                assertEquals(-1, Native.invoke("wrong thread"))
                assertEquals(37, Exact.invoke("handler arguments"))
                assertEquals("handler arguments", Host.received)
                assertEquals(1, thread.publications)
            } finally {
                owner.sync(publish = false) { Host.stop() }
                Exact.owner = null
            }
        }
    }

    @Test fun invokeAlsoWorksWhenTheHostRunsOnTheCallingThread() {
        Exact.owner = null
        Host.start()
        var publications = 0
        Exact.turned = { publications++ }
        try {
            assertEquals(37, Exact.invoke("main-thread host"))
            assertEquals(1, publications)
            assertEquals("main-thread host", Host.received)
        } finally { Host.stop(); Exact.turned = {} }
        assertEquals(-1, Exact.invoke("no host"))
    }

    @Test @Config(sdk = [29]) fun angleAndBindReadDisplayRotationOnApi29() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val display = shadowOf(Legacy.display(activity))
        display.setRotation(Surface.ROTATION_90)
        assertEquals(90, Extensions.angle(activity))
        display.setRotation(Surface.ROTATION_180)
        assertEquals(180, Extensions.angle(activity))
        display.setRotation(Surface.ROTATION_270)
        assertEquals(270, Extensions.angle(activity))
        display.setRotation(Surface.ROTATION_0)
        assertEquals(0, Extensions.angle(activity))
        assertEquals(0, Extensions.angle(null))
        Extensions.bind(activity)
        val previous = Extensions.front
        try {
            Extensions.front = { activity }
            display.setRotation(Surface.ROTATION_90)
            assertEquals(90, ExtensionContext(activity.applicationContext, "test").orientation)
        } finally {
            Extensions.front = previous
        }
    }

    private fun moduleWords(id: Int, body: String): IntArray {
        val bytes = body.toByteArray(Charsets.UTF_8)
        val bodyWords = 1 + (bytes.size + 3) / 4
        val words = IntArray(3 + bodyWords)
        words[0] = Requests.MODULE
        words[1] = id
        words[2] = bodyWords
        words[3] = bytes.size
        for (k in bytes.indices) {
            words[4 + k / 4] = words[4 + k / 4] or ((bytes[k].toInt() and 0xff) shl (8 * (k % 4)))
        }
        return words
    }

    private fun cancelPictureWords(id: Int, target: Int): IntArray =
        intArrayOf(Requests.CANCEL_PICTURE, id, 1, target)

    @Test fun retiredPictureRequestNeverStartsAtMainDispatchAndCancelsInFlightSignal() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        var started = 0
        var liveCancel: PictureCancellation? = null
        var livePlatformSignal: android.os.CancellationSignal? = null
        val probe = object : ExactExtension(ExtensionContext(activity.applicationContext, "probe-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                started++
                liveCancel = cancel
                livePlatformSignal = cancel.acquireSignal()!!.signal
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("probe-photos", probe)
        try {
            // Case 1: hide arrives on owner thread (notePictureCancellations) BEFORE queued main-thread dispatch runs,
            // including an ID with the high bit set (negative as signed 32-bit Int).
            val reqBody = """{"extension":"probe-photos","picture":"photos:1","width":40,"height":30,"fit":"cover","owned":false}"""
            for ((reqId, cancelId) in listOf(42 to 43, (Int.MIN_VALUE + 7) to (Int.MIN_VALUE + 8))) {
                val cancelFirst = cancelPictureWords(cancelId, reqId)
                Extensions.notePictureCancellations(cancelFirst)
                Extensions.call(reqId, reqBody)
                assertEquals("retired request $reqId must not invoke extension.picture", 0, started)
                Requests.detached(cancelFirst, null)
            }

            // Case 2: already-dispatched requests (including high-bit IDs) retire immediately on owner thread and cancel platform signals off-thread.
            for ((reqId, cancelId) in listOf(44 to 45, (Int.MIN_VALUE + 9) to (Int.MIN_VALUE + 10))) {
                val before = started
                Extensions.call(reqId, reqBody)
                assertEquals(before + 1, started)
                val cancel = liveCancel!!
                val platformSignal = livePlatformSignal!!
                assertFalse(cancel.isCanceled)
                assertFalse(platformSignal.isCanceled)
                assertTrue(Extensions.hasInFlightPictureForTests(reqId))
                val cancelLive = cancelPictureWords(cancelId, reqId)
                Extensions.notePictureCancellations(cancelLive)
                assertTrue("in-flight PictureCancellation $reqId retires immediately on owner thread", cancel.isCanceled)
                Extensions.flushPictureCancelsForTests()
                assertTrue("in-flight platform CancellationSignal $reqId cancels off-thread", platformSignal.isCanceled)
                assertFalse(Extensions.hasInFlightPictureForTests(reqId))
                Requests.detached(cancelLive, null)
            }
        } finally {
            Extensions.installForTests("probe-photos", null)
            Extensions.clearPictureStateForTests()
        }
    }

    @Test fun throwingCancellationListenerDoesNotBreakBatchOrDispatcher() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val handles = ArrayList<PictureCancellation>()
        val platformSignals = ArrayList<android.os.CancellationSignal>()
        val providerCancelled = java.util.concurrent.CountDownLatch(1)
        val probe = object : ExactExtension(ExtensionContext(activity.applicationContext, "throw-cancel-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                val sig = cancel.acquireSignal()!!.signal
                if (handles.isEmpty()) {
                    // Same-request throwing extension callback must not suppress this request's platform signal cancellation.
                    sig.setOnCancelListener { providerCancelled.countDown() }
                    cancel.onCancel { throw RuntimeException("listener exploded") }
                }
                handles += cancel
                platformSignals += sig
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("throw-cancel-photos", probe)
        try {
            val reqBody = """{"extension":"throw-cancel-photos","picture":"photos:1","width":40,"height":30,"fit":"cover","owned":false}"""
            Extensions.call(71, reqBody)
            Extensions.call(72, reqBody)
            assertEquals(2, handles.size)
            val batch = cancelPictureWords(73, 71) + cancelPictureWords(74, 72)
            Extensions.notePictureCancellations(batch)
            Extensions.flushPictureCancelsForTests()
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertTrue("same-request provider cancellation still fires despite throwing extension listener",
                providerCancelled.await(5, java.util.concurrent.TimeUnit.SECONDS))
            assertTrue("first platform signal cancelled despite throwing listener", platformSignals[0].isCanceled)
            assertTrue("second cancellation in same batch still ran", platformSignals[1].isCanceled)
            assertFalse(Extensions.hasInFlightPictureForTests(71))
            assertFalse(Extensions.hasInFlightPictureForTests(72))
            Requests.detached(batch, null)

            // Dispatcher remains usable for later picture requests.
            Extensions.call(75, reqBody)
            assertEquals(3, handles.size)
            assertFalse(handles[2].isCanceled)
            assertFalse(platformSignals[2].isCanceled)
            assertTrue(Extensions.hasInFlightPictureForTests(75))
        } finally {
            Extensions.installForTests("throw-cancel-photos", null)
            Extensions.clearPictureStateForTests()
            Extensions.flushPictureCancelsForTests()
        }
    }

    @Test fun appModuleReceivesCancelPicturePayloadWithoutInterference() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Host.answered.clear()
        Host.refused.clear()
        Extensions.clearPictureStateForTests()
        val session = checkNotNull(ModuleSession.open(activity))
        try {
            val body = """{"cancelPicture":{"album":"recent"}}"""
            val words = moduleWords(51, body)
            Extensions.notePictureCancellations(words)
            Requests.detached(words, session)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals(listOf(51 to body), Host.answered)
            assertTrue("app module call must not be refused", Host.refused.isEmpty())
        } finally {
            session.end()
            shadowOf(android.os.Looper.getMainLooper()).idle()
            Host.answered.clear()
            Host.refused.clear()
            Extensions.clearPictureStateForTests()
        }
    }

    @Test fun synchronousPictureFailureUnregistersAndCancelsSignal() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Host.answered.clear()
        Host.refused.clear()
        var captured: PictureCancellation? = null
        var capturedSignal: android.os.CancellationSignal? = null
        val throwing = object : ExactExtension(ExtensionContext(activity.applicationContext, "throwing-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                captured = cancel
                capturedSignal = cancel.acquireSignal()!!.signal
                cancel.onCancel { throw RuntimeException("cleanup listener exploded") }
                throw IllegalStateException("sync picture failure")
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("throwing-photos", throwing)
        try {
            val reqBody = """{"extension":"throwing-photos","picture":"photos:bad","width":40,"height":30,"fit":"cover","owned":false}"""
            Extensions.call(61, reqBody)
            assertNotNull(captured)
            assertTrue("cancellation handle retires immediately on synchronous failure", captured!!.isCanceled)
            Extensions.flushPictureCancelsForTests()
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertTrue("platform signal must be cancelled on synchronous failure", capturedSignal!!.isCanceled)
            assertFalse("signal must not remain registered after synchronous failure", Extensions.hasInFlightPictureForTests(61))
            assertEquals("original provider error must be preserved over throwing cleanup listener",
                listOf(Triple(61, "Error", "sync picture failure")), Host.refused)
        } finally {
            Extensions.installForTests("throwing-photos", null)
            Extensions.clearPictureStateForTests()
            Host.answered.clear()
            Host.refused.clear()
        }
    }

    @Test fun providerCancellationRoutesThroughNullAnswerNotPermanentFailure() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Host.answered.clear()
        Host.refused.clear()
        Host.pictures.clear()
        var locallyCancelledSignal: android.os.CancellationSignal? = null
        var hostCancelHandle: PictureCancellation? = null
        val cancelling = object : ExactExtension(ExtensionContext(activity.applicationContext, "cancel-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                hostCancelHandle = cancel
                if (source == "photos:local-abort") {
                    cancel.acquireSignal()!!.use { lease ->
                        lease.signal.cancel()
                        locallyCancelledSignal = lease.signal
                    }
                }
                reply(null, null)
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("cancel-photos", cancelling)
        try {
            // Case 1: provider replies (null, null) without cancelling its platform signal.
            Extensions.call(81, """{"extension":"cancel-photos","picture":"photos:aborted","width":40,"height":30,"fit":"cover","owned":false}""")
            assertFalse("signal must be unregistered after retryable cancellation", Extensions.hasInFlightPictureForTests(81))
            assertEquals("provider cancellation routes through null answer", listOf(81 to null), Host.answered)
            assertTrue("provider cancellation must not send permanent picture error", Host.pictures.isEmpty())
            assertTrue("provider cancellation must not refuse module", Host.refused.isEmpty())

            // Case 2: extension cancels its own platform signal before returning (null, null) while host ticket is still live.
            Extensions.call(82, """{"extension":"cancel-photos","picture":"photos:local-abort","width":40,"height":30,"fit":"cover","owned":false}""")
            assertTrue("local platform signal was cancelled", locallyCancelledSignal!!.isCanceled)
            assertFalse("host ticket remained live", hostCancelHandle!!.isCanceled)
            assertFalse("ticket unregistered after retryable cancellation", Extensions.hasInFlightPictureForTests(82))
            assertEquals("local platform cancellation still delivers null answer for retry",
                listOf(81 to null, 82 to null), Host.answered)
            assertTrue("local platform cancellation must not send permanent picture error", Host.pictures.isEmpty())
            assertTrue("local platform cancellation must not refuse module", Host.refused.isEmpty())
        } finally {
            Extensions.installForTests("cancel-photos", null)
            Extensions.clearPictureStateForTests()
            Host.answered.clear()
            Host.refused.clear()
            Host.pictures.clear()
        }
    }

    @Test fun cancellationListenerInNoOwnerModeRunsOnMainThreadHost() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Exact.owner = null
        Host.start()
        var invokeResult: Int? = null
        var ranOnMain = false
        val probe = object : ExactExtension(ExtensionContext(activity.applicationContext, "no-owner-cancel-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                cancel.onCancel {
                    ranOnMain = android.os.Looper.myLooper() == android.os.Looper.getMainLooper()
                    invokeResult = Exact.invoke("""{"event":"no-owner-cancel"}""")
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("no-owner-cancel-photos", probe)
        try {
            Extensions.call(85, """{"extension":"no-owner-cancel-photos","picture":"photos:main","width":40,"height":30,"fit":"cover","owned":false}""")
            Extensions.notePictureCancellations(cancelPictureWords(86, 85))
            assertNull("callback is deferred until after current main turn", invokeResult)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertTrue("owner=0 cancellation callback runs on main looper", ranOnMain)
            assertEquals("callback reaches registered main-thread host", 37, invokeResult)
            assertEquals("""{"event":"no-owner-cancel"}""", Host.received)
        } finally {
            Extensions.installForTests("no-owner-cancel-photos", null)
            Extensions.clearPictureStateForTests()
            Host.stop()
        }
    }

    @Test fun platformCancelSubmissionFailureRetriesAndDeliversOriginalSignal() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        var handle: PictureCancellation? = null
        val signals = ArrayList<android.os.CancellationSignal>()
        val probe = object : ExactExtension(ExtensionContext(activity.applicationContext, "oom-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                handle = cancel
                signals += cancel.acquireSignal()!!.signal
                signals += cancel.acquireSignal()!!.signal
            }
        }
        val failedOnce = java.util.concurrent.atomic.AtomicBoolean(false)
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("oom-photos", probe)
        PictureCancels.platformCancelExecutor = java.util.concurrent.Executor { task ->
            if (failedOnce.compareAndSet(false, true)) throw OutOfMemoryError("pthread_create failed")
            PictureCancels.delegatePlatformCancelForTests(task)
        }
        try {
            Extensions.call(87, """{"extension":"oom-photos","picture":"photos:oom","width":40,"height":30,"fit":"cover","owned":false}""")
            assertNotNull(handle)
            // Must not throw OutOfMemoryError out of owner-thread cancellation handling.
            Extensions.notePictureCancellations(cancelPictureWords(88, 87))
            assertTrue("request still retires immediately despite executor failure", handle!!.isCanceled)
            assertFalse("request unregistered despite executor failure", Extensions.hasInFlightPictureForTests(87))
            // Off-UI background retry delivers both original signals without idling the main looper.
            Extensions.flushPictureCancelsForTests()
            assertTrue("first original signal cancelled via background retry", signals[0].isCanceled)
            assertTrue("second original signal cancelled via background retry", signals[1].isCanceled)
        } finally {
            var drainError: Throwable? = null
            try {
                PictureCancels.resetExecutorsForTests()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                Extensions.installForTests("oom-photos", null)
                Extensions.clearPictureStateForTests()
            }
            if (drainError != null) throw drainError
        }
    }

    @Test fun flushPictureCancelsForTestsFailsOnTimeout() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val entered = java.util.concurrent.CountDownLatch(1)
        val release = java.util.concurrent.CountDownLatch(1)
        val probe = object : ExactExtension(ExtensionContext(activity.applicationContext, "stuck-cancel-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                cancel.acquireSignal()!!.signal.setOnCancelListener {
                    entered.countDown()
                    release.await()
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("stuck-cancel-photos", probe)
        try {
            Extensions.call(89, """{"extension":"stuck-cancel-photos","picture":"photos:stuck","width":40,"height":30,"fit":"cover","owned":false}""")
            Extensions.notePictureCancellations(cancelPictureWords(90, 89))
            assertTrue(entered.await(5, java.util.concurrent.TimeUnit.SECONDS))
            var timedOut = false
            try {
                Extensions.flushPictureCancelsForTests(timeoutMs = 25L)
            } catch (_: AssertionError) {
                timedOut = true
            }
            assertTrue("flushPictureCancelsForTests must fail when active platform cancellation times out", timedOut)
        } finally {
            var drainError: Throwable? = null
            try {
                release.countDown()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                Extensions.installForTests("stuck-cancel-photos", null)
                Extensions.clearPictureStateForTests()
            }
            if (drainError != null) throw drainError
        }
    }

    @Test fun mainThreadPictureAtFullCapacityDefersAndLoadsWithoutError() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Host.answered.clear()
        Host.refused.clear()
        Host.pictures.clear()
        val heldLeases = ArrayList<SignalLease>()
        val holder = object : ExactExtension(ExtensionContext(activity.applicationContext, "holder-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                heldLeases += cancel.acquireSignal()!!
            }
        }
        var ranDeferredOnMain = false
        val mainExt = object : ExactExtension(ExtensionContext(activity.applicationContext, "main-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                when (source) {
                    "photos:deferred-load" -> cancel.whenSignal { _ ->
                        ranDeferredOnMain = android.os.Looper.myLooper() == android.os.Looper.getMainLooper()
                        val bmp = android.graphics.Bitmap.createBitmap(2, 2, android.graphics.Bitmap.Config.ARGB_8888)
                        reply(bmp, null)
                    }
                    "photos:deferred-abort" -> cancel.whenSignal { _ ->
                        throw android.os.OperationCanceledException("provider aborted")
                    }
                    "photos:sync-with-signal" -> cancel.withSignal { _ ->
                        val bmp = android.graphics.Bitmap.createBitmap(2, 2, android.graphics.Bitmap.Config.ARGB_8888)
                        reply(bmp, null)
                    }
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("holder-photos", holder)
        Extensions.installForTests("main-photos", mainExt)
        try {
            // 1. Occupy every cancellation slot.
            for (k in 0 until PictureCancels.MAX_PLATFORM_CANCEL_WORKERS) {
                Extensions.call(90 + k, """{"extension":"holder-photos","picture":"photos:held-$k","width":40,"height":30,"fit":"cover","owned":false}""")
            }
            assertEquals(0, PictureCancels.availablePermitsForTests())

            // 2. A main-thread extension using whenSignal defers cleanly while saturated: no refusal, no error.
            Extensions.call(99, """{"extension":"main-photos","picture":"photos:deferred-load","width":40,"height":30,"fit":"cover","owned":false}""")
            assertEquals("deferred picture waits for capacity", 1, PictureCancels.waitingCountForTests())
            assertTrue("in-flight deferred picture stays registered", Extensions.hasInFlightPictureForTests(99))
            assertTrue("capacity exhaustion must not refuse picture", Host.refused.isEmpty())
            assertTrue("capacity exhaustion must not fail picture", Host.pictures.isEmpty())
            assertTrue("deferred picture stays live instead of cancelling", Host.answered.isEmpty())

            // 3. A live main-thread extension that calls synchronous withSignal at full capacity settles via retryable null answer, never permanent refusal.
            Extensions.call(100, """{"extension":"main-photos","picture":"photos:sync-with-signal","width":40,"height":30,"fit":"cover","owned":false}""")
            assertFalse(Extensions.hasInFlightPictureForTests(100))
            assertTrue("sync withSignal saturation must not refuse picture", Host.refused.isEmpty())
            assertTrue("sync withSignal saturation must not emit permanent picture error", Host.pictures.isEmpty())
            assertEquals("sync withSignal saturation routes through retryable null answer", listOf(100 to null), Host.answered)

            // 4. Release one held slot: request 99 wakes on main, loads the SAME picture without emitting error, and returns its slot.
            heldLeases.removeAt(0).close()
            assertTrue(PictureCancels.flushAdmissionsForTests())
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertTrue("deferred main-thread picture ran on main looper", ranDeferredOnMain)
            assertEquals("no deferred picture remains waiting", 0, PictureCancels.waitingCountForTests())
            assertEquals("completed deferred picture returned its slot", 1, PictureCancels.availablePermitsForTests())
            assertFalse("loaded picture unregistered", Extensions.hasInFlightPictureForTests(99))
            assertTrue("no permanent refusal emitted", Host.refused.isEmpty())
            assertEquals("same picture delivered bitmap without error", 1, Host.pictures.size)
            assertEquals(99, Host.pictures[0].first)
            assertNotNull("bitmap delivered for picture 99", Host.pictures[0].second)
            assertNull("no error emitted for picture 99", Host.pictures[0].third)

            // 5. Refill the freed slot, queue a deferred picture that throws OperationCanceledException while live,
            //    and confirm releasing a slot settles it via retryable null answer rather than permanent refusal.
            Extensions.call(98, """{"extension":"holder-photos","picture":"photos:held-refill","width":40,"height":30,"fit":"cover","owned":false}""")
            assertEquals(0, PictureCancels.availablePermitsForTests())
            Extensions.call(101, """{"extension":"main-photos","picture":"photos:deferred-abort","width":40,"height":30,"fit":"cover","owned":false}""")
            assertEquals(1, PictureCancels.waitingCountForTests())
            heldLeases.removeAt(0).close()
            assertTrue(PictureCancels.flushAdmissionsForTests())
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals(0, PictureCancels.waitingCountForTests())
            assertFalse(Extensions.hasInFlightPictureForTests(101))
            assertTrue("deferred live cancellation must not refuse picture", Host.refused.isEmpty())
            assertEquals("deferred live cancellation must not emit picture error", 1, Host.pictures.size)
            assertEquals("deferred live cancellation routes through retryable null answer",
                listOf(100 to null, 101 to null), Host.answered)
        } finally {
            var drainError: Throwable? = null
            try {
                for (lease in heldLeases) lease.close()
                heldLeases.clear()
                Extensions.clearPictureStateForTests()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                Extensions.installForTests("holder-photos", null)
                Extensions.installForTests("main-photos", null)
                Host.answered.clear()
                Host.refused.clear()
                Host.pictures.clear()
            }
            if (drainError != null) throw drainError
        }
    }

    @Test fun settledPictureDropsQueuedSecondWhenSignalAndRetainsRunningPeerCapacity() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Host.answered.clear()
        Host.refused.clear()
        Host.pictures.clear()
        val heldTasks = java.util.concurrent.LinkedBlockingQueue<Runnable>()
        val heldQueued = java.util.concurrent.atomic.AtomicReference<java.util.concurrent.CountDownLatch>()
        val heldExecutor = java.util.concurrent.Executor { task ->
            heldTasks.add(task)
            heldQueued.get()?.countDown()
        }
        val heldLeases = ArrayList<SignalLease>()
        var secondEntered = false
        var retrySecondEntered = false
        var settledHandle: PictureCancellation? = null
        val peerEntered = java.util.concurrent.CountDownLatch(1)
        val releasePeer = java.util.concurrent.CountDownLatch(1)
        val peerDone = java.util.concurrent.CountDownLatch(1)
        val peerExec = Executors.newSingleThreadExecutor()
        val holder = object : ExactExtension(ExtensionContext(activity.applicationContext, "reuse-holder")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                heldLeases += cancel.acquireSignal()!!
            }
        }
        val dual = object : ExactExtension(ExtensionContext(activity.applicationContext, "dual-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                when (source) {
                    "photos:dual-reply" -> {
                        settledHandle = cancel
                        val queued = java.util.concurrent.CountDownLatch(1)
                        heldQueued.set(queued)
                        cancel.whenSignal(heldExecutor) { _ -> secondEntered = true }
                        assertTrue("second task queued on held executor before reply",
                            queued.await(5, java.util.concurrent.TimeUnit.SECONDS))
                        cancel.whenSignal { _ ->
                            val bmp = android.graphics.Bitmap.createBitmap(2, 2, android.graphics.Bitmap.Config.ARGB_8888)
                            reply(bmp, null)
                        }
                    }
                    "photos:dual-abort" -> {
                        val queued = java.util.concurrent.CountDownLatch(1)
                        heldQueued.set(queued)
                        cancel.whenSignal(heldExecutor) { _ -> retrySecondEntered = true }
                        assertTrue("second task queued on held executor before abort",
                            queued.await(5, java.util.concurrent.TimeUnit.SECONDS))
                        cancel.whenSignal { _ -> throw android.os.OperationCanceledException("live provider cancel") }
                    }
                    "photos:running-peer" -> {
                        cancel.whenSignal(peerExec) { _ ->
                            peerEntered.countDown()
                            releasePeer.await(5, java.util.concurrent.TimeUnit.SECONDS)
                            peerDone.countDown()
                        }
                        assertTrue("peer entered provider before primary replies", peerEntered.await(5, java.util.concurrent.TimeUnit.SECONDS))
                        cancel.whenSignal { _ ->
                            val bmp = android.graphics.Bitmap.createBitmap(2, 2, android.graphics.Bitmap.Config.ARGB_8888)
                            reply(bmp, null)
                        }
                    }
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("reuse-holder", holder)
        Extensions.installForTests("dual-photos", dual)
        try {
            // 1. First whenSignal replies while second is held queued on its executor; reuse all 8 slots, then release second.
            Extensions.call(110, """{"extension":"dual-photos","picture":"photos:dual-reply","width":40,"height":30,"fit":"cover","owned":false}""")
            assertEquals("first reply delivered picture", 1, Host.pictures.size)
            assertEquals(110, Host.pictures[0].first)
            assertFalse(Extensions.hasInFlightPictureForTests(110))
            assertEquals("second task is held on its executor", 1, heldTasks.size)

            for (k in 0 until PictureCancels.MAX_PLATFORM_CANCEL_WORKERS) {
                Extensions.call(130 + k, """{"extension":"reuse-holder","picture":"photos:slot-$k","width":40,"height":30,"fit":"cover","owned":false}""")
            }
            assertEquals("all 8 slots reassigned", 0, PictureCancels.availablePermitsForTests())

            heldTasks.remove().run()
            assertFalse("settled request must drop queued second callback after slots are reused", secondEntered)
            assertEquals("dropped callback must not re-queue for capacity", 0, PictureCancels.waitingCountForTests())
            assertEquals(1, Host.pictures.size)
            assertTrue(Host.refused.isEmpty())

            // Even once capacity returns, the settled handle stays closed for admission.
            for (lease in heldLeases) lease.close()
            heldLeases.clear()
            Extensions.clearPictureStateForTests()
            Extensions.flushPictureCancelsForTests()
            assertEquals(PictureCancels.MAX_PLATFORM_CANCEL_WORKERS, PictureCancels.availablePermitsForTests())
            val settled = checkNotNull(settledHandle)
            assertNull("settled handle refuses new acquireSignal", settled.acquireSignal())
            settled.whenSignal { _ -> secondEntered = true }
            assertFalse("settled handle refuses new whenSignal", secondEntered)

            // 2. Retryable OperationCanceledException settlement also invalidates a held second callback.
            Extensions.call(111, """{"extension":"dual-photos","picture":"photos:dual-abort","width":40,"height":30,"fit":"cover","owned":false}""")
            assertEquals(listOf(111 to null), Host.answered)
            assertEquals(1, heldTasks.size)
            for (k in 0 until PictureCancels.MAX_PLATFORM_CANCEL_WORKERS) {
                Extensions.call(140 + k, """{"extension":"reuse-holder","picture":"photos:slot2-$k","width":40,"height":30,"fit":"cover","owned":false}""")
            }
            assertEquals(0, PictureCancels.availablePermitsForTests())
            heldTasks.remove().run()
            assertFalse("retryable cancellation settlement must drop queued second callback", retrySecondEntered)
            assertEquals(0, PictureCancels.waitingCountForTests())
            assertEquals(listOf(111 to null), Host.answered)

            for (lease in heldLeases) lease.close()
            heldLeases.clear()
            Extensions.clearPictureStateForTests()
            Extensions.flushPictureCancelsForTests()
            assertEquals(PictureCancels.MAX_PLATFORM_CANCEL_WORKERS, PictureCancels.availablePermitsForTests())

            // 3. When a peer callback is already running when reply settles, its permit stays reserved until it returns.
            Extensions.call(112, """{"extension":"dual-photos","picture":"photos:running-peer","width":40,"height":30,"fit":"cover","owned":false}""")
            assertEquals("primary delivered picture while peer stays running", 2, Host.pictures.size)
            assertEquals("running peer retains its permit until it returns",
                PictureCancels.MAX_PLATFORM_CANCEL_WORKERS - 1, PictureCancels.availablePermitsForTests())
            releasePeer.countDown()
            assertTrue(peerDone.await(5, java.util.concurrent.TimeUnit.SECONDS))
            peerExec.submit {}.get(5, java.util.concurrent.TimeUnit.SECONDS)
            assertEquals("peer permit returns once peer exits provider",
                PictureCancels.MAX_PLATFORM_CANCEL_WORKERS, PictureCancels.availablePermitsForTests())
        } finally {
            var drainError: Throwable? = null
            try {
                releasePeer.countDown()
                for (lease in heldLeases) lease.close()
                heldLeases.clear()
                Extensions.clearPictureStateForTests()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                peerExec.shutdownNow()
                Extensions.installForTests("reuse-holder", null)
                Extensions.installForTests("dual-photos", null)
                Host.answered.clear()
                Host.refused.clear()
                Host.pictures.clear()
            }
            if (drainError != null) throw drainError
        }
    }

    @Test fun backgroundWhenSignalDeliveriesReachMainThreadHostInNoOwnerMode() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Exact.owner = null
        Host.answered.clear()
        Host.refused.clear()
        Host.pictures.clear()
        Host.start()
        Host.requireHostThread = true
        var turnedCount = 0
        Exact.turned = { turnedCount++ }
        val bg = Executors.newSingleThreadExecutor()
        val bgFinished = java.util.concurrent.CountDownLatch(3)
        val ranOffMain = java.util.concurrent.atomic.AtomicInteger(0)
        val probe = object : ExactExtension(ExtensionContext(activity.applicationContext, "bg-no-owner")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                cancel.whenSignal(bg) { _ ->
                    if (android.os.Looper.myLooper() != android.os.Looper.getMainLooper()) ranOffMain.incrementAndGet()
                    try {
                        when (source) {
                            "photos:bg-cancel" -> throw android.os.OperationCanceledException("provider aborted off main")
                            "photos:bg-bitmap" -> {
                                val bmp = android.graphics.Bitmap.createBitmap(2, 2, android.graphics.Bitmap.Config.ARGB_8888)
                                reply(bmp, null)
                            }
                            "photos:bg-fail" -> throw IllegalStateException("background provider boom")
                        }
                    } finally {
                        bgFinished.countDown()
                    }
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("bg-no-owner", probe)
        try {
            Extensions.call(121, """{"extension":"bg-no-owner","picture":"photos:bg-cancel","width":40,"height":30,"fit":"cover","owned":false}""")
            Extensions.call(122, """{"extension":"bg-no-owner","picture":"photos:bg-bitmap","width":40,"height":30,"fit":"cover","owned":false}""")
            Extensions.call(123, """{"extension":"bg-no-owner","picture":"photos:bg-fail","width":40,"height":30,"fit":"cover","owned":false}""")
            assertTrue("all three background whenSignal tasks ran", bgFinished.await(5, java.util.concurrent.TimeUnit.SECONDS))
            bg.submit {}.get(5, java.util.concurrent.TimeUnit.SECONDS)
            assertEquals("all three callbacks executed off main", 3, ranOffMain.get())
            // Before idling main, none of the background deliveries have run on main yet (none dropped on bg thread).
            assertTrue(Host.answered.isEmpty())
            assertTrue(Host.pictures.isEmpty())
            assertTrue(Host.refused.isEmpty())

            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals("retryable cancellation delivered on main-thread host", listOf(121 to null), Host.answered)
            assertEquals("bitmap reply delivered on main-thread host", 1, Host.pictures.size)
            assertEquals(122, Host.pictures[0].first)
            assertNotNull(Host.pictures[0].second)
            assertNull(Host.pictures[0].third)
            assertEquals("provider failure refusal delivered on main-thread host",
                listOf(Triple(123, "Error", "background provider boom")), Host.refused)
            assertTrue("posted background replies woke main-thread renderer", turnedCount >= 3)
            assertEquals(PictureCancels.MAX_PLATFORM_CANCEL_WORKERS, PictureCancels.availablePermitsForTests())
        } finally {
            var drainError: Throwable? = null
            try {
                Extensions.clearPictureStateForTests()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                bg.shutdownNow()
                Extensions.installForTests("bg-no-owner", null)
                Exact.turned = {}
                Host.stop()
                Host.answered.clear()
                Host.refused.clear()
                Host.pictures.clear()
            }
            if (drainError != null) throw drainError
        }
    }

    @Test fun hideBetweenReplyInitiationAndHostDeliveryCancelsRunningPeerAndDropsQueuedCallback() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Exact.owner = null
        Host.answered.clear()
        Host.refused.clear()
        Host.pictures.clear()
        Host.start()
        Host.requireHostThread = true
        val heldTasks = java.util.concurrent.LinkedBlockingQueue<Runnable>()
        val heldQueued = java.util.concurrent.CountDownLatch(1)
        val heldExecutor = java.util.concurrent.Executor { task ->
            heldTasks.add(task)
            heldQueued.countDown()
        }
        val peerExec = Executors.newSingleThreadExecutor()
        val replyExec = Executors.newSingleThreadExecutor()
        val peerEntered = java.util.concurrent.CountDownLatch(1)
        val peerCancelled = java.util.concurrent.CountDownLatch(1)
        val peerDone = java.util.concurrent.CountDownLatch(1)
        val replyInitiated = java.util.concurrent.CountDownLatch(1)
        var queuedEntered = false
        val probe = object : ExactExtension(ExtensionContext(activity.applicationContext, "in-transit-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                cancel.whenSignal(heldExecutor) { _ -> queuedEntered = true }
                cancel.whenSignal(peerExec) { sig ->
                    sig.setOnCancelListener { peerCancelled.countDown() }
                    peerEntered.countDown()
                    if (sig.isCanceled) peerCancelled.countDown()
                    peerCancelled.await(5, java.util.concurrent.TimeUnit.SECONDS)
                    peerDone.countDown()
                }
                replyExec.execute {
                    assertTrue(heldQueued.await(5, java.util.concurrent.TimeUnit.SECONDS))
                    assertTrue(peerEntered.await(5, java.util.concurrent.TimeUnit.SECONDS))
                    val bmp = android.graphics.Bitmap.createBitmap(2, 2, android.graphics.Bitmap.Config.ARGB_8888)
                    reply(bmp, null)
                    replyInitiated.countDown()
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("in-transit-photos", probe)
        try {
            Extensions.call(150, """{"extension":"in-transit-photos","picture":"photos:in-transit","width":40,"height":30,"fit":"cover","owned":false}""")
            assertTrue("background reply initiated", replyInitiated.await(5, java.util.concurrent.TimeUnit.SECONDS))
            replyExec.submit {}.get(5, java.util.concurrent.TimeUnit.SECONDS)
            // Reply is queued on main looper in transit to the host, not yet delivered.
            assertTrue("reply has not reached main host yet", Host.pictures.isEmpty())
            assertTrue("handle stays reachable for host retirement while reply is in transit",
                Extensions.hasInFlightPictureForTests(150))

            // Even before hide arrives, settlement already closed admission for the queued second callback.
            assertEquals(1, heldTasks.size)
            heldTasks.remove().run()
            assertFalse("queued callback dropped once reply settled admission", queuedEntered)

            // Host hide arrives between reply initiation and host delivery: must interrupt the running peer.
            Extensions.notePictureCancellations(cancelPictureWords(151, 150))
            assertTrue("host hide while reply is in transit cancels running peer signal",
                peerCancelled.await(5, java.util.concurrent.TimeUnit.SECONDS))
            assertTrue(peerDone.await(5, java.util.concurrent.TimeUnit.SECONDS))
            Extensions.flushPictureCancelsForTests()
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertTrue("retired in-transit picture reply suppressed at host delivery", Host.pictures.isEmpty())
            assertFalse(Extensions.hasInFlightPictureForTests(150))
            assertEquals(PictureCancels.MAX_PLATFORM_CANCEL_WORKERS, PictureCancels.availablePermitsForTests())
        } finally {
            var drainError: Throwable? = null
            try {
                peerCancelled.countDown()
                Extensions.clearPictureStateForTests()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                peerExec.shutdownNow()
                replyExec.shutdownNow()
                Extensions.installForTests("in-transit-photos", null)
                Host.stop()
                Host.answered.clear()
                Host.refused.clear()
                Host.pictures.clear()
            }
            if (drainError != null) throw drainError
        }
    }

    @Test fun boundedExecutorBackpressureOnCapacityWakeLoadsBothPicturesWithoutError() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Exact.owner = null
        Host.answered.clear()
        Host.refused.clear()
        Host.pictures.clear()
        val heldLeases = ArrayList<SignalLease>()
        val holder = object : ExactExtension(ExtensionContext(activity.applicationContext, "bp-holder")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                heldLeases += cancel.acquireSignal()!!
            }
        }
        // Single worker + single queue slot: while worker is held, 1 queued admission fits and a 2nd rejects.
        val bounded = java.util.concurrent.ThreadPoolExecutor(
            1, 1, 60L, java.util.concurrent.TimeUnit.SECONDS,
            java.util.concurrent.ArrayBlockingQueue(1),
        )
        val workerHeld = java.util.concurrent.CountDownLatch(1)
        val releaseWorker = java.util.concurrent.CountDownLatch(1)
        val bothDone = java.util.concurrent.CountDownLatch(2)
        val boundedExt = object : ExactExtension(ExtensionContext(activity.applicationContext, "bounded-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                cancel.whenSignal(bounded) { _ ->
                    val bmp = android.graphics.Bitmap.createBitmap(2, 2, android.graphics.Bitmap.Config.ARGB_8888)
                    reply(bmp, null)
                    bothDone.countDown()
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("bp-holder", holder)
        Extensions.installForTests("bounded-photos", boundedExt)
        try {
            bounded.execute {
                workerHeld.countDown()
                releaseWorker.await(5, java.util.concurrent.TimeUnit.SECONDS)
            }
            assertTrue(workerHeld.await(5, java.util.concurrent.TimeUnit.SECONDS))

            // 1. Saturate all 8 cancellation slots and queue two pictures on the bounded executor.
            for (k in 0 until PictureCancels.MAX_PLATFORM_CANCEL_WORKERS) {
                Extensions.call(160 + k, """{"extension":"bp-holder","picture":"photos:bp-$k","width":40,"height":30,"fit":"cover","owned":false}""")
            }
            assertEquals(0, PictureCancels.availablePermitsForTests())

            Extensions.call(170, """{"extension":"bounded-photos","picture":"photos:bp-1","width":40,"height":30,"fit":"cover","owned":false}""")
            Extensions.call(171, """{"extension":"bounded-photos","picture":"photos:bp-2","width":40,"height":30,"fit":"cover","owned":false}""")
            assertEquals(2, PictureCancels.waitingCountForTests())

            // 2. Return two permits so both waiters are eligible while bounded has only 1 free queue entry:
            //    the second hits temporary RejectedExecutionException backpressure and must stay retryable without error.
            heldLeases.removeAt(0).close()
            heldLeases.removeAt(0).close()
            assertTrue(PictureCancels.flushAdmissionsForTests())
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertTrue("temporary backpressure must not refuse picture", Host.refused.isEmpty())
            assertTrue("temporary backpressure must not emit picture error", Host.pictures.isEmpty())
            assertTrue("temporary backpressure must not cancel picture", Host.answered.isEmpty())
            assertTrue(Extensions.hasInFlightPictureForTests(170))
            assertTrue(Extensions.hasInFlightPictureForTests(171))

            // 3. Drain the bounded executor: both pictures load cleanly without emitting error.
            releaseWorker.countDown()
            assertTrue("both pictures completed after bounded executor drained",
                bothDone.await(5, java.util.concurrent.TimeUnit.SECONDS))
            bounded.submit {}.get(5, java.util.concurrent.TimeUnit.SECONDS)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertTrue("no refusal emitted", Host.refused.isEmpty())
            assertTrue("no cancellation emitted", Host.answered.isEmpty())
            assertEquals("both pictures delivered bitmaps without error",
                setOf(170, 171), Host.pictures.map { it.first }.toSet())
            assertTrue("both delivered non-null bitmaps", Host.pictures.all { it.second != null && it.third == null })
            assertEquals(0, PictureCancels.waitingCountForTests())
        } finally {
            var drainError: Throwable? = null
            try {
                releaseWorker.countDown()
                for (lease in heldLeases) lease.close()
                heldLeases.clear()
                Extensions.clearPictureStateForTests()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                bounded.shutdownNow()
                Extensions.installForTests("bp-holder", null)
                Extensions.installForTests("bounded-photos", null)
                Host.answered.clear()
                Host.refused.clear()
                Host.pictures.clear()
            }
            if (drainError != null) throw drainError
        }
    }

    @Test fun explicitMainExecutorReplyOnIdleNoOwnerReaderSchedulesWake() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Exact.owner = null
        Host.answered.clear()
        Host.refused.clear()
        Host.pictures.clear()
        Host.start()
        Host.requireHostThread = true
        var turnedCount = 0
        Exact.turned = { turnedCount++ }
        val mainHandler = android.os.Handler(android.os.Looper.getMainLooper())
        val explicitMain = java.util.concurrent.Executor { task -> mainHandler.post(task) }
        val probe = object : ExactExtension(ExtensionContext(activity.applicationContext, "explicit-main-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                cancel.whenSignal(explicitMain) { _ ->
                    val bmp = android.graphics.Bitmap.createBitmap(2, 2, android.graphics.Bitmap.Config.ARGB_8888)
                    reply(bmp, null)
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("explicit-main-photos", probe)
        try {
            // 1. Idle owner=0 reader: explicit main-Handler executor delivers bitmap on main and must wake the reader.
            Extensions.call(180, """{"extension":"explicit-main-photos","picture":"photos:idle-1","width":40,"height":30,"fit":"cover","owned":false}""")
            assertTrue(PictureCancels.flushAdmissionsForTests())
            assertTrue("explicit main executor runs asynchronously", Host.pictures.isEmpty())
            assertEquals("no wake before reply delivers", 0, turnedCount)

            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals("bitmap delivered on main thread host", 1, Host.pictures.size)
            assertEquals(180, Host.pictures[0].first)
            assertNotNull(Host.pictures[0].second)
            assertNull(Host.pictures[0].third)
            assertEquals("idle owner=0 reader woke to paint without subsequent input", 1, turnedCount)

            // 2. Multiple main-thread replies in one turn coalesce into a single reader wake.
            turnedCount = 0
            Extensions.call(181, """{"extension":"explicit-main-photos","picture":"photos:idle-2","width":40,"height":30,"fit":"cover","owned":false}""")
            Extensions.call(182, """{"extension":"explicit-main-photos","picture":"photos:idle-3","width":40,"height":30,"fit":"cover","owned":false}""")
            assertTrue(PictureCancels.flushAdmissionsForTests())
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals(3, Host.pictures.size)
            assertEquals("coalesced wake ran once for same-turn replies", 1, turnedCount)
        } finally {
            var drainError: Throwable? = null
            try {
                Extensions.clearPictureStateForTests()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                Extensions.installForTests("explicit-main-photos", null)
                Exact.turned = {}
                Host.stop()
                Host.answered.clear()
                Host.refused.clear()
                Host.pictures.clear()
            }
            if (drainError != null) throw drainError
        }
    }

    @Test fun losingPeerCancellationDoesNotUnregisterWinningBitmapReply() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Exact.owner = null
        Host.answered.clear()
        Host.refused.clear()
        Host.pictures.clear()
        Host.start()
        Host.requireHostThread = true
        val winnerExec = Executors.newSingleThreadExecutor()
        val loserExec = Executors.newSingleThreadExecutor()
        val loserEntered = java.util.concurrent.CountDownLatch(1)
        val winnerReplied = java.util.concurrent.CountDownLatch(1)
        val loserDone = java.util.concurrent.CountDownLatch(1)
        val probe = object : ExactExtension(ExtensionContext(activity.applicationContext, "race-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                cancel.whenSignal(loserExec) { _ ->
                    loserEntered.countDown()
                    assertTrue(winnerReplied.await(5, java.util.concurrent.TimeUnit.SECONDS))
                    try {
                        throw android.os.OperationCanceledException("losing peer cancelled")
                    } finally {
                        loserDone.countDown()
                    }
                }
                cancel.whenSignal(winnerExec) { _ ->
                    assertTrue(loserEntered.await(5, java.util.concurrent.TimeUnit.SECONDS))
                    val bmp = android.graphics.Bitmap.createBitmap(2, 2, android.graphics.Bitmap.Config.ARGB_8888)
                    reply(bmp, null)
                    winnerReplied.countDown()
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("race-photos", probe)
        try {
            Extensions.call(155, """{"extension":"race-photos","picture":"photos:race-cancel","width":40,"height":30,"fit":"cover","owned":false}""")
            assertTrue(winnerReplied.await(5, java.util.concurrent.TimeUnit.SECONDS))
            assertTrue(loserDone.await(5, java.util.concurrent.TimeUnit.SECONDS))
            loserExec.submit {}.get(5, java.util.concurrent.TimeUnit.SECONDS)
            winnerExec.submit {}.get(5, java.util.concurrent.TimeUnit.SECONDS)

            // Winning delivery's handle MUST stay registered while main delivery is held.
            assertTrue("losing peer cancellation must not unregister winning delivery",
                Extensions.hasInFlightPictureForTests(155))
            assertTrue("losing peer must not send retryable null answer", Host.answered.isEmpty())

            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals("winning bitmap reached host without being dropped", 1, Host.pictures.size)
            assertEquals(155, Host.pictures[0].first)
            assertNotNull(Host.pictures[0].second)
            assertNull(Host.pictures[0].third)
            assertTrue(Host.answered.isEmpty())
            assertTrue(Host.refused.isEmpty())
            assertFalse(Extensions.hasInFlightPictureForTests(155))
            assertEquals(PictureCancels.MAX_PLATFORM_CANCEL_WORKERS, PictureCancels.availablePermitsForTests())
        } finally {
            var drainError: Throwable? = null
            try {
                winnerReplied.countDown()
                loserEntered.countDown()
                Extensions.clearPictureStateForTests()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                winnerExec.shutdownNow()
                loserExec.shutdownNow()
                Extensions.installForTests("race-photos", null)
                Host.stop()
                Host.answered.clear()
                Host.refused.clear()
                Host.pictures.clear()
            }
            if (drainError != null) throw drainError
        }
    }

    @Test fun rejectedRetiredSubmissionStillWakesLiveWaiterWithoutNewPermit() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Exact.owner = null
        Host.answered.clear()
        Host.refused.clear()
        Host.pictures.clear()
        val heldLeases = ArrayList<SignalLease>()
        val holder = object : ExactExtension(ExtensionContext(activity.applicationContext, "slot-holder")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                heldLeases += cancel.acquireSignal()!!
            }
        }
        val worker = Executors.newSingleThreadExecutor()
        val firstSubmitEntered = java.util.concurrent.CountDownLatch(1)
        val firstRetired = java.util.concurrent.CountDownLatch(1)
        val liveDone = java.util.concurrent.CountDownLatch(1)
        val submitCount = java.util.concurrent.atomic.AtomicInteger(0)
        val scriptedExec = PictureExecutor { task ->
            val n = submitCount.incrementAndGet()
            if (n == 1) {
                firstSubmitEntered.countDown()
                assertTrue(firstRetired.await(5, java.util.concurrent.TimeUnit.SECONDS))
                PictureDispatchResult.BACKPRESSURED
            } else {
                worker.execute(task)
                PictureDispatchResult.ACCEPTED
            }
        }
        val probe = object : ExactExtension(ExtensionContext(activity.applicationContext, "retired-reject-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                cancel.whenSignal(scriptedExec) { _ ->
                    val bmp = android.graphics.Bitmap.createBitmap(2, 2, android.graphics.Bitmap.Config.ARGB_8888)
                    reply(bmp, null)
                    liveDone.countDown()
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("slot-holder", holder)
        Extensions.installForTests("retired-reject-photos", probe)
        try {
            // 1. Hold 7 of 8 permits, leaving 1 permit (so only 1 in-flight dispatch slot on scriptedExec).
            for (k in 0 until PictureCancels.MAX_PLATFORM_CANCEL_WORKERS - 1) {
                Extensions.call(190 + k, """{"extension":"slot-holder","picture":"photos:hold-$k","width":40,"height":30,"fit":"cover","owned":false}""")
            }
            assertEquals(1, PictureCancels.availablePermitsForTests())

            // 2. Dispatch request 200 (takes the sole in-flight dispatch slot and pauses in tryExecute)
            //    and request 201 (waits in the lane because inFlight == availablePermits == 1).
            Extensions.call(200, """{"extension":"retired-reject-photos","picture":"photos:retire-me","width":40,"height":30,"fit":"cover","owned":false}""")
            assertTrue("first submission entered tryExecute",
                firstSubmitEntered.await(5, java.util.concurrent.TimeUnit.SECONDS))
            Extensions.call(201, """{"extension":"retired-reject-photos","picture":"photos:live-waiter","width":40,"height":30,"fit":"cover","owned":false}""")
            assertTrue("live waiter queued behind the single in-flight submission",
                PictureCancels.awaitWaitingCountForTests(1))

            // 3. Retire 200, then let 200's submission return BACKPRESSURED with NO further permit release:
            //    releasing 200's in-flight slot must immediately wake and load live waiter 201!
            Extensions.notePictureCancellations(cancelPictureWords(202, 200))
            firstRetired.countDown()
            assertTrue("live waiter proceeded without another permit release",
                liveDone.await(5, java.util.concurrent.TimeUnit.SECONDS))
            worker.submit {}.get(5, java.util.concurrent.TimeUnit.SECONDS)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals("all 7 held permits remained untouched", 1, PictureCancels.availablePermitsForTests())
            assertEquals("live waiter 201 loaded without error", 1, Host.pictures.size)
            assertEquals(201, Host.pictures[0].first)
            assertNotNull(Host.pictures[0].second)
            assertNull(Host.pictures[0].third)
            assertTrue(Host.refused.isEmpty())
        } finally {
            var drainError: Throwable? = null
            try {
                firstRetired.countDown()
                for (lease in heldLeases) lease.close()
                heldLeases.clear()
                Extensions.clearPictureStateForTests()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                worker.shutdownNow()
                Extensions.installForTests("slot-holder", null)
                Extensions.installForTests("retired-reject-photos", null)
                Host.answered.clear()
                Host.refused.clear()
                Host.pictures.clear()
            }
            if (drainError != null) throw drainError
        }
    }

    @Test fun shutDownExecutorWrapperSettlesPictureOnceAndStopsRetrying() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        Exact.owner = null
        Host.answered.clear()
        Host.refused.clear()
        Host.pictures.clear()
        val wrappedPool = Executors.newSingleThreadExecutor()
        val wrapperAttempts = java.util.concurrent.atomic.AtomicInteger(0)
        val plainWrapper = java.util.concurrent.Executor { task ->
            wrapperAttempts.incrementAndGet()
            wrappedPool.execute(task)
        }
        wrappedPool.shutdown()

        val customWorker = Executors.newSingleThreadExecutor()
        val customBackpressuredOnce = java.util.concurrent.atomic.AtomicBoolean(false)
        val customClosed = java.util.concurrent.atomic.AtomicBoolean(false)
        val customClosedAttempts = java.util.concurrent.atomic.AtomicInteger(0)
        val customRecoveredDone = java.util.concurrent.CountDownLatch(1)
        val customExec = PictureExecutor { task ->
            if (customClosed.get()) {
                customClosedAttempts.incrementAndGet()
                PictureDispatchResult.CLOSED
            } else if (customBackpressuredOnce.compareAndSet(false, true)) {
                PictureDispatchResult.BACKPRESSURED
            } else {
                customWorker.execute(task)
                PictureDispatchResult.ACCEPTED
            }
        }
        val probe = object : ExactExtension(ExtensionContext(activity.applicationContext, "closure-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                when (source) {
                    "photos:wrapped-closed" -> cancel.whenSignal(plainWrapper) { _ ->
                        fail("shut-down wrapped executor must never enter provider")
                    }
                    "photos:custom-backpressure", "photos:custom-closed" -> cancel.whenSignal(customExec) { _ ->
                        val bmp = android.graphics.Bitmap.createBitmap(2, 2, android.graphics.Bitmap.Config.ARGB_8888)
                        reply(bmp, null)
                        customRecoveredDone.countDown()
                    }
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("closure-photos", probe)
        try {
            // 1. Plain Executor wrapper around a shut-down ExecutorService settles once and stops retrying.
            Extensions.call(210, """{"extension":"closure-photos","picture":"photos:wrapped-closed","width":40,"height":30,"fit":"cover","owned":false}""")
            assertTrue(PictureCancels.flushAdmissionsForTests())
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals("plain wrapper around shut-down service settles once", 1, Host.refused.size)
            assertEquals(210, Host.refused[0].first)
            assertFalse(Extensions.hasInFlightPictureForTests(210))
            assertEquals("no retry queued after closure", 0, PictureCancels.waitingCountForTests())
            assertEquals("stopped retrying after single rejection", 1, wrapperAttempts.get())

            // 2. PictureExecutor BACKPRESSURED retries and loads cleanly without error.
            Extensions.call(211, """{"extension":"closure-photos","picture":"photos:custom-backpressure","width":40,"height":30,"fit":"cover","owned":false}""")
            assertTrue("backpressured PictureExecutor recovered and loaded picture",
                customRecoveredDone.await(5, java.util.concurrent.TimeUnit.SECONDS))
            customWorker.submit {}.get(5, java.util.concurrent.TimeUnit.SECONDS)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals(1, Host.pictures.size)
            assertEquals(211, Host.pictures[0].first)
            assertNotNull(Host.pictures[0].second)
            assertNull(Host.pictures[0].third)
            assertEquals(1, Host.refused.size)

            // 3. PictureExecutor CLOSED settles once and stops retrying.
            customClosed.set(true)
            Extensions.call(212, """{"extension":"closure-photos","picture":"photos:custom-closed","width":40,"height":30,"fit":"cover","owned":false}""")
            assertTrue(PictureCancels.flushAdmissionsForTests())
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals("closed PictureExecutor settled once", 2, Host.refused.size)
            assertEquals(212, Host.refused[1].first)
            assertFalse(Extensions.hasInFlightPictureForTests(212))
            assertEquals(0, PictureCancels.waitingCountForTests())
            assertEquals("closed PictureExecutor attempted only once", 1, customClosedAttempts.get())
        } finally {
            var drainError: Throwable? = null
            try {
                Extensions.clearPictureStateForTests()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                customWorker.shutdownNow()
                Extensions.installForTests("closure-photos", null)
                Host.answered.clear()
                Host.refused.clear()
                Host.pictures.clear()
            }
            if (drainError != null) throw drainError
        }
    }
}
