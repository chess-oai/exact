package exact.calls

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Looper
import android.telecom.DisconnectCause
import androidx.core.telecom.CallAttributesCompat
import androidx.core.telecom.CallControlResult
import androidx.core.telecom.CallControlScope
import androidx.core.telecom.CallEndpointCompat
import com.google.firebase.messaging.RemoteMessage
import dev.exact.canvas.Activations
import dev.exact.canvas.CallsPush
import dev.exact.canvas.CallsPushTokenProvider
import dev.exact.canvas.Cause
import dev.exact.canvas.Claims
import dev.exact.canvas.ExtensionContext
import dev.exact.canvas.ExtensionInvokeTest.Host
import dev.exact.canvas.ForegroundService
import dev.exact.canvas.ForegroundServices
import java.time.Duration
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.coroutines.EmptyCoroutineContext
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.emptyFlow
import org.json.JSONArray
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

/** Android incoming-call push wake & Core-Telecom carrier tests (LLP 1133.033 D9, D11, D12; expo/exact#2348). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], manifest = Config.NONE, shadows = [Host::class])
class CallsCarrierAndroidTest {
    private class FakeScope(val callId: String) : CallControlScope {
        val asked = ArrayList<String>()
        val mutedFlow = MutableSharedFlow<Boolean>(extraBufferCapacity = 4)
        override val coroutineContext = EmptyCoroutineContext
        override fun getCallId() = android.os.ParcelUuid(UUID.nameUUIDFromBytes(callId.toByteArray()))
        override suspend fun setActive(): CallControlResult { asked += "setActive"; return CallControlResult.Success() }
        override suspend fun setInactive(): CallControlResult { asked += "setInactive"; return CallControlResult.Success() }
        override suspend fun answer(callType: Int): CallControlResult { asked += "answer:$callType"; return CallControlResult.Success() }
        override suspend fun disconnect(disconnectCause: DisconnectCause): CallControlResult {
            asked += "disconnect:${disconnectCause.code}"
            return CallControlResult.Success()
        }
        override suspend fun requestEndpointChange(endpoint: CallEndpointCompat): CallControlResult = CallControlResult.Success()
        override val currentCallEndpoint: Flow<CallEndpointCompat> = emptyFlow()
        override val availableEndpoints: Flow<List<CallEndpointCompat>> = emptyFlow()
        override val isMuted: Flow<Boolean> = mutedFlow
    }

    private class FakeBackend : CallsBackend {
        data class Entry(
            val attributes: CallAttributesCompat,
            val scope: FakeScope,
            val onAnswer: suspend (Int) -> Unit,
            val onDisconnect: suspend (DisconnectCause) -> Unit,
            val onSetActive: suspend () -> Unit,
            val onSetInactive: suspend () -> Unit,
        )

        val entries = ArrayList<Entry>()
        var delayAddCall: CompletableDeferred<Unit>? = null

        override suspend fun addCall(
            attributes: CallAttributesCompat,
            onAnswer: suspend (Int) -> Unit,
            onDisconnect: suspend (DisconnectCause) -> Unit,
            onSetActive: suspend () -> Unit,
            onSetInactive: suspend () -> Unit,
            block: CallControlScope.() -> Unit,
        ) {
            delayAddCall?.await()
            val scope = FakeScope(attributes.displayName.toString())
            entries += Entry(attributes, scope, onAnswer, onDisconnect, onSetActive, onSetInactive)
            scope.block()
        }
    }

    private val app: Context get() = RuntimeEnvironment.getApplication()
    private val main get() = shadowOf(Looper.getMainLooper())
    private val changes = java.util.concurrent.CopyOnWriteArrayList<String>()
    private lateinit var backend: FakeBackend
    private var service: ForegroundService.Call? = null

    @Before fun setup() {
        changes.clear()
        Host.onChanged = { changes += it }
        Host.eligibility.clear()
        CallsCarrier.resetForTest()
        CallsPush.resetForTest()
        CallsModule.attributes = null
        CallsModule.control = null
        CallsModule.notification = null
        app.getSharedPreferences("exact.calls.push", Context.MODE_PRIVATE).edit().clear().commit()

        val info = ServiceInfo().apply {
            packageName = app.packageName
            name = ForegroundService.Call::class.java.name
        }
        ServiceInfo::class.java.getDeclaredField("mForegroundServiceType").apply { isAccessible = true }
            .setInt(info, ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        shadowOf(app.packageManager).addOrUpdateService(info)

        backend = FakeBackend()
        CallsCarrier.backendForTest = backend
        CallsCarrier.fullScreenAllowedForTest = true
        CallsPush.carrierForTest = CallsCarrier
        CallsPush.grantedOverrideForTest = true
    }

    @After fun teardown() {
        Host.onChanged = {}
        CallsCarrier.resetForTest()
        CallsPush.resetForTest()
        Claims.held.toList().forEach { it.release() }
        service?.onDestroy()
        service = null
        CallsModule.attributes = null
        CallsModule.control = null
        CallsModule.notification = null
    }

    private fun startCallService(): ForegroundService.Call {
        val intent = shadowOf(RuntimeEnvironment.getApplication()).nextStartedService
        assertNotNull("Call foreground service must have been started", intent)
        val svc = Robolectric.buildService(ForegroundService.Call::class.java).create().get()
        svc.onStartCommand(intent, 0, 1)
        service = svc
        return svc
    }

    private fun topics(prefix: String): List<JSONObject> =
        changes.filter { it.startsWith(prefix) }.map { JSONObject(it.removePrefix(prefix)) }

    @Test fun parsePayloadMatchesIosEnvelopeRules() {
        val full = CallsPush.parsePayload(
            mapOf(
                "exact-call" to """{"id":"c-1","handle":"+15551234567","handleType":"phoneNumber","displayName":"Alice","video":true,"expiry":1000,"data":{"room":"r1"}}""",
            ),
        )!!
        assertEquals("c-1", full.id)
        assertEquals("+15551234567", full.handle)
        assertEquals("phoneNumber", full.handleType)
        assertEquals("Alice", full.displayName)
        assertTrue(full.video)
        assertEquals(5_000L, full.expiryMs) // clamped to minimum 5s
        assertEquals("""{"room":"r1"}""", full.data)

        val fallback = CallsPush.parsePayload(
            mapOf("exact-call" to """{"id":"c-2","handle":"bob","handleType":"bogus","expiry":999999}""", "data" to "opaque-token"),
        )!!
        assertEquals("generic", fallback.handleType)
        assertEquals(180_000L, fallback.expiryMs) // clamped to maximum 180s
        assertEquals("opaque-token", fallback.data)

        assertNull(CallsPush.parsePayload(emptyMap()))
        assertNull(CallsPush.parsePayload(mapOf("exact-call" to "not-json")))
        assertNull(CallsPush.parsePayload(mapOf("exact-call" to """{"id":"","handle":"x"}""")))
        assertNull(CallsPush.parsePayload(mapOf("exact-call" to """{"id":"c-3"}""")))
        assertNull(CallsPush.parsePayload(mapOf("exact-call" to """{"id":123,"handle":"x"}""")))
    }

    @Test fun coldFcmPushStartsPhoneCallServiceHydratesWakesAndSurvivesEarlySnapshot() {
        // Even with RECORD_AUDIO granted, a push start must claim `phoneCall` alone (Android 14 FGS rule; D11/D12).
        shadowOf(RuntimeEnvironment.getApplication()).grantPermissions(Manifest.permission.RECORD_AUDIO)
        var bootCount = 0
        var bootReady: ((Boolean) -> Unit)? = null
        CallsCarrier.sessionStarterForTest = { _, ready -> bootCount++; bootReady = ready }

        var settled = false
        val payload = mapOf(
            "exact-call" to """{"id":"cold-1","handle":"+15555550100","handleType":"phoneNumber","displayName":"Ada","video":false,"data":{"sig":"abc"}}""",
        )
        CallsPush.deliver(app, payload) { settled = true }
        main.idle()

        assertEquals("headless boot requested once", 1, bootCount)
        assertTrue("ringing lock-screen flag enabled", CallsPush.ringing)
        assertEquals(1, backend.entries.size)
        assertEquals(CallAttributesCompat.DIRECTION_INCOMING, backend.entries[0].attributes.direction)
        assertEquals("tel", backend.entries[0].attributes.address.scheme)
        assertEquals("+15555550100", backend.entries[0].attributes.address.schemeSpecificPart)

        val claim = CallsCarrier.calls["cold-1"]!!.claim!!
        assertEquals("FCM push claims phoneCall alone", setOf("phoneCall"), claim.types)
        val svc = startCallService()
        val fgNotif = shadowOf(svc).lastForegroundNotification
        assertNotNull(fgNotif)
        assertEquals(Notification.CATEGORY_CALL, fgNotif.category)

        // Duplicate live id & malformed push are rejected without booting again or adding another call.
        var dupSettled = false
        CallsPush.deliver(app, payload) { dupSettled = true }
        main.idle()
        assertTrue(dupSettled)
        assertEquals(1, backend.entries.size)
        assertEquals(1, bootCount)

        // Headless boot finishes and instantiates `@exact/calls` (`start: load`).
        val module = CallsModule(ExtensionContext(app, "calls"))
        bootReady?.invoke(true)
        main.idle()

        val hydrated = topics("exact-hydrate:")
        assertEquals(1, hydrated.size)
        assertEquals("cold-1", hydrated[0].getJSONObject("entry").getString("id"))
        assertEquals("reportIncomingCall", hydrated[0].getString("source"))

        val wakes = topics("exact-wake:")
        assertEquals(1, wakes.size)
        assertEquals("callincoming", wakes[0].getString("event"))
        assertEquals("cold-1", wakes[0].getJSONArray("args").getJSONObject(0).getString("id"))
        assertEquals("""{"sig":"abc"}""", wakes[0].getJSONArray("args").getString(1))
        assertFalse("FCM custody holds until callincoming wake settles", settled)

        // An early runner snapshot before hydration echoes back must NOT end the cold call.
        module.later("exact:listed", JSONObject().put("entries", JSONArray()), null, Cause("app")) {}
        main.idle()
        assertTrue("unsynced cold call survives empty initial snapshot", CallsCarrier.calls.containsKey("cold-1"))
        assertTrue(backend.entries[0].scope.asked.isEmpty())

        // Completing the wake releases FCM custody.
        val wakeId = wakes[0].getString("id")
        module.context.ended.remove(wakeId)?.invoke("completed")
        assertTrue(settled)
    }

    @Test fun preAttachNotificationDeclineHydratesAndReplaysHangupOnAttach() {
        CallsCarrier.sessionStarterForTest = { _, _ -> }
        var settled = false
        CallsPush.deliver(
            app,
            mapOf("exact-call" to """{"id":"cold-dec","handle":"bob","displayName":"Bob"}"""),
        ) { settled = true }
        main.idle()
        startCallService()

        // User taps Decline on the notification BEFORE JS finishes booting.
        val receiver = CallActionReceiver()
        receiver.onReceive(app, Intent(app, CallActionReceiver::class.java).setAction("exact.calls.decline").putExtra("id", "cold-dec"))
        main.idle()

        assertTrue(settled)
        assertFalse(CallsPush.ringing)
        assertFalse(CallsCarrier.calls.containsKey("cold-dec"))
        assertEquals(listOf("disconnect:${DisconnectCause.REJECTED}"), backend.entries[0].scope.asked)

        // When JS attaches, carrier still hydrates the entry first and then replays `hangup`.
        CallsModule(ExtensionContext(app, "calls"))
        main.idle()
        val hydrated = topics("exact-hydrate:")
        val choices = topics("exact-choice:")
        assertEquals(1, hydrated.size)
        assertEquals("cold-dec", hydrated[0].getJSONObject("entry").getString("id"))
        assertEquals(1, choices.size)
        assertEquals("hangup", choices[0].getString("choice"))
    }

    @Test fun notificationAnswerIntentRequiresNotifyAliasUpgradesMicrophoneAndAnswers() {
        shadowOf(RuntimeEnvironment.getApplication()).grantPermissions(Manifest.permission.RECORD_AUDIO)
        CallsCarrier.sessionStarterForTest = { _, _ -> }
        CallsPush.deliver(
            app,
            mapOf("exact-call" to """{"id":"ans-1","handle":"carol","displayName":"Carol"}"""),
        ) {}
        main.idle()
        startCallService()

        val module = CallsModule(ExtensionContext(app, "calls"))
        main.idle()
        assertEquals(setOf("phoneCall"), CallsCarrier.calls["ans-1"]!!.claim!!.types)

        // Spoofed intent targeting MainActivity (not `.Notify`) is dropped.
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val spoofed = Intent().setComponent(ComponentName(app.packageName, "dev.exact.app.MainActivity"))
            .putExtra(CallsPush.ACTION_EXTRA, "answer").putExtra(CallsPush.ID_EXTRA, "ans-1")
        assertTrue(CallsPush.receiveIntent(activity, spoofed))
        main.idle()
        assertTrue("spoofed intent did not answer", backend.entries[0].scope.asked.isEmpty())

        // Genuine `.Notify` Answer intent upgrades `Call` FGS to `phoneCall|microphone`, answers Telecom, and replays sticky audio.
        val real = CallsPush.answerIntent(app, "ans-1")
        assertEquals(Activations.ALIAS, real.component?.className)
        assertTrue(CallsPush.receiveIntent(activity, real))
        main.idle()

        assertEquals(setOf("phoneCall", "microphone"), CallsCarrier.calls["ans-1"]!!.claim!!.types)
        assertEquals(listOf("answer:${CallAttributesCompat.CALL_TYPE_AUDIO_CALL}"), backend.entries[0].scope.asked)
        assertFalse("ringing flag cleared after answer", CallsPush.ringing)
        assertEquals(listOf("answer"), topics("exact-choice:").map { it.getString("choice") })

        // Late-attaching Tier-3 `callAudio` observer immediately receives sticky `Activated`.
        val events = ArrayList<String>()
        val unsub = CallsModule.callAudio { ev ->
            events += when (ev) {
                is CallAudioEvent.Activated -> "activated:${ev.id}"
                is CallAudioEvent.Deactivated -> "deactivated:${ev.id}"
                is CallAudioEvent.Reset -> "reset"
            }
        }
        assertEquals(listOf("activated:ans-1"), events)
        unsub()
        module.destroy {}
    }

    @Test fun ringExpiryEndsUnansweredAndReleasesService() {
        CallsCarrier.sessionStarterForTest = { _, _ -> }
        var settled = false
        CallsPush.deliver(
            app,
            mapOf("exact-call" to """{"id":"exp-1","handle":"dan","expiry":5000}"""),
        ) { settled = true }
        main.idle()
        startCallService()

        main.idleFor(Duration.ofMillis(4999))
        assertTrue(CallsCarrier.calls.containsKey("exp-1"))
        main.idleFor(Duration.ofMillis(1))
        main.idle()

        assertTrue(settled)
        assertFalse(CallsCarrier.calls.containsKey("exp-1"))
        assertFalse(CallsPush.ringing)
        assertEquals(listOf("disconnect:${DisconnectCause.MISSED}"), backend.entries[0].scope.asked)
    }

    @Test fun secondIncomingCallPostsSecondaryNotificationAndHoldsFirstOnAnswer() {
        val module = CallsModule(ExtensionContext(app, "calls"))
        val first = JSONObject().put("id", "c1").put("handle", "alice").put("displayName", "Alice")
            .put("direction", "outgoing").put("state", "connected")
        module.later("exact:listed", JSONObject().put("entries", JSONArray().put(first)), null, Cause("app")) {}
        main.idle()
        startCallService()

        // Second incoming call arrives via push while `c1` is active.
        CallsPush.deliver(
            app,
            mapOf("exact-call" to """{"id":"c2","handle":"bob","displayName":"Bob"}"""),
        ) {}
        main.idle()

        val nm = app.getSystemService(NotificationManager::class.java)
        val notifications = shadowOf(nm).allNotifications
        assertEquals("foreground call notification plus dedicated secondary ringing notification", 2, notifications.size)
        assertTrue(notifications.all { it.category == Notification.CATEGORY_CALL })
        assertEquals(
            setOf("Alice", "Bob"),
            notifications.map { it.extras.getCharSequence(Notification.EXTRA_TITLE)?.toString() }.toSet(),
        )

        // Answering `c2` holds `c1` (`setInactive`) and clears the secondary ringing notification.
        CallsCarrier.notificationAction(app, "c2", "answer")
        main.idle()
        assertTrue("first call put on hold", backend.entries[0].scope.asked.contains("setInactive"))
        assertTrue("second call answered", backend.entries[1].scope.asked.contains("answer:${CallAttributesCompat.CALL_TYPE_AUDIO_CALL}"))
        assertEquals("secondary notification cancelled after answer, leaving foreground call notification", 1, shadowOf(nm).allNotifications.size)
        val choices = topics("exact-choice:").map { "${it.getString("key")}:${it.getString("choice")}" }
        assertTrue("hold emitted for c1 ($choices)", "c1:hold" in choices)
        assertTrue("answer emitted for c2 ($choices)", "c2:answer" in choices)
    }

    @Test fun resumeUpgradesMicrophoneTypeAndSystemMuteFlowRelaysChoices() {
        val module = CallsModule(ExtensionContext(app, "calls"))
        val entry = JSONObject().put("id", "m1").put("handle", "eve").put("displayName", "Eve")
            .put("direction", "outgoing").put("state", "connected")
        module.later("exact:listed", JSONObject().put("entries", JSONArray().put(entry)), null, Cause("app")) {}
        main.idle()
        startCallService()

        assertEquals("starts phoneCall alone without RECORD_AUDIO", setOf("phoneCall"), CallsCarrier.calls["m1"]!!.claim!!.types)
        shadowOf(RuntimeEnvironment.getApplication()).grantPermissions(Manifest.permission.RECORD_AUDIO)
        module.resumed()
        main.idle()
        assertEquals("resume upgrades claim to phoneCall|microphone", setOf("phoneCall", "microphone"), CallsCarrier.calls["m1"]!!.claim!!.types)

        // Telecom system mute toggles relay `mute` and `unmute` choices.
        backend.entries[0].scope.mutedFlow.tryEmit(true)
        main.idle()
        backend.entries[0].scope.mutedFlow.tryEmit(false)
        main.idle()
        assertEquals(listOf("mute", "unmute"), topics("exact-choice:").map { it.getString("choice") })
    }

    @Test fun callsPushSubscriptionFetchesTokenWithoutPostNotificationsAndRotates() {
        var requested = 0
        var completeRequest: ((String?, String?, String?) -> Unit)? = null
        CallsPush.tokenProviderForTest = object : CallsPushTokenProvider {
            override fun cached(app: Context) = CallsPush.savedSubscription(app)
            override fun requestSubscription(app: Context, done: (String?, String?, String?) -> Unit) {
                requested++
                completeRequest = done
            }
        }
        val module = CallsModule(ExtensionContext(app, "calls"))
        var initial: JSONObject? = null
        module.later("callsPushSubscription", JSONObject(), null, Cause("app")) { initial = it }
        assertTrue(initial!!.isNull("exact:answer"))
        assertEquals(1, requested)

        completeRequest!!.invoke("fcm-call-tok", "fid-call-1", null)
        main.idle()
        assertEquals(listOf("calls.callsPushSubscription"), changes.toList())

        var ready: JSONObject? = null
        module.later("callsPushSubscription", JSONObject(), null, Cause("app")) { ready = it }
        val sub = ready!!.getJSONObject("exact:answer")
        assertEquals("fcm-call-tok", sub.getString("token"))
        assertEquals(app.packageName, sub.getString("appId"))
        assertEquals("fid-call-1", sub.getString("installationId"))

        changes.clear()
        val svc = Robolectric.buildService(CallsPushService::class.java).get()
        svc.onNewToken("fcm-call-tok-2")
        main.idle()
        assertEquals(listOf("calls.callsPushSubscription"), changes.toList())
        module.later("callsPushSubscription", JSONObject(), null, Cause("app")) { ready = it }
        assertEquals("fcm-call-tok-2", ready.getJSONObject("exact:answer").getString("token"))
    }

    @Test fun standaloneCallsPushServiceRoutesExactCallDataMessage() {
        CallsCarrier.sessionStarterForTest = { _, _ -> }
        val module = CallsModule(ExtensionContext(app, "calls"))
        val svc = Robolectric.buildService(CallsPushService::class.java).get()
        val message = RemoteMessage.Builder("sender").setMessageId("voip-1")
            .addData("exact-call", """{"id":"svc-1","handle":"zoe","displayName":"Zoe"}""")
            .build()
        val worker = Executors.newSingleThreadExecutor()
        try {
            val done = worker.submit { svc.onMessageReceived(message) }
            val limit = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
            while (topics("exact-wake:").isEmpty() && !done.isDone && System.nanoTime() < limit) {
                main.idle()
                Thread.sleep(20)
            }
            val wakes = topics("exact-wake:")
            assertEquals(1, wakes.size)
            assertEquals("callincoming", wakes[0].getString("event"))
            module.context.ended.remove(wakes[0].getString("id"))?.invoke("completed")
            done.get(5, TimeUnit.SECONDS)
        } finally {
            worker.shutdownNow()
        }
    }

    @Test fun notificationRefreshesAfterTelecomRegistersCall() {
        val gate = CompletableDeferred<Unit>()
        backend.delayAddCall = gate
        var styled = 0
        CallsModule.notification = { _, _ -> styled++ }
        val module = CallsModule(ExtensionContext(app, "calls"))
        val entry = JSONObject().put("id", "race-1").put("handle", "bob").put("displayName", "Bob")
            .put("direction", "incoming").put("state", "ringing")
        module.later("exact:listed", JSONObject().put("entries", JSONArray().put(entry)), null, Cause("app")) {}
        startCallService()
        main.idle()
        assertEquals("initial startForeground styles once before Telecom finishes addCall", 1, styled)

        gate.complete(Unit)
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (styled < 2 && System.nanoTime() < deadline) {
            main.idle()
            Thread.sleep(10)
        }
        main.idle()
        assertEquals("Telecom registration re-posts CallStyle so Android 13+ exempts it without POST_NOTIFICATIONS", 2, styled)
        val notif = shadowOf(app.getSystemService(NotificationManager::class.java)).allNotifications.last()
        assertEquals("Bob", notif.extras.getCharSequence(Notification.EXTRA_TITLE)?.toString())
    }
}
