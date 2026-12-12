// Host-owned process-wide Core-Telecom + FCM incoming-call carrier on Android
// (LLP 1133.033 D9, D11, D12, D15; expo/exact#2348).
//
// Owns the process's single Core-Telecom `CallsManager`, `ForegroundService.Call`
// claims, `CallStyle` notifications (including dedicated secondary notifications
// when a second call rings over an ongoing one), lock-screen `showWhenLocked` /
// `turnScreenOn` coordination, ring expiry timers, cold FCM `exact-call` delivery
// before JS boots, `exact-hydrate:` + `callincoming` wake queuing, pre-attach
// choice replay, and a sticky Tier-3 `CallAudioEvent` observer.
package exact.calls

import android.Manifest
import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Person
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.telecom.DisconnectCause
import android.util.Log
import androidx.core.telecom.CallAttributesCompat
import androidx.core.telecom.CallControlResult
import androidx.core.telecom.CallControlScope
import androidx.core.telecom.CallsManager
import dev.exact.canvas.CallsPush
import dev.exact.canvas.CallsPushCarrier
import dev.exact.canvas.Cause
import dev.exact.canvas.ExtensionContext
import dev.exact.canvas.ForegroundClaim
import dev.exact.canvas.ForegroundPermit
import dev.exact.canvas.ForegroundServices
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicBoolean

/** Tier-3 call-audio lifecycle event delivered synchronously by [CallsCarrier.observeAudio]. */
sealed class CallAudioEvent {
    class Activated(val id: String, val scope: CallControlScope) : CallAudioEvent()
    class Deactivated(val id: String) : CallAudioEvent()
    object Reset : CallAudioEvent()
}

/** Core-Telecom seam so unit tests drive cold push, addCall, hold, mute, and disconnect deterministically. */
internal interface CallsBackend {
    suspend fun addCall(
        attributes: CallAttributesCompat,
        onAnswer: suspend (callType: Int) -> Unit,
        onDisconnect: suspend (disconnectCause: DisconnectCause) -> Unit,
        onSetActive: suspend () -> Unit,
        onSetInactive: suspend () -> Unit,
        block: CallControlScope.() -> Unit,
    )
}

private class SystemCallsBackend(app: Context) : CallsBackend {
    private val manager: CallsManager by lazy {
        CallsManager(app.applicationContext).also {
            it.registerAppWithTelecom(
                CallsManager.CAPABILITY_BASELINE or CallsManager.CAPABILITY_SUPPORTS_VIDEO_CALLING,
            )
        }
    }

    override suspend fun addCall(
        attributes: CallAttributesCompat,
        onAnswer: suspend (callType: Int) -> Unit,
        onDisconnect: suspend (disconnectCause: DisconnectCause) -> Unit,
        onSetActive: suspend () -> Unit,
        onSetInactive: suspend () -> Unit,
        block: CallControlScope.() -> Unit,
    ) {
        manager.addCall(attributes, onAnswer, onDisconnect, onSetActive, onSetInactive, block)
    }
}

/** Process-wide call carrier shared by `CallsModule`, `CallActionReceiver`, `ExactActivity`, and FCM services. */
object CallsCarrier : CallsPushCarrier {
    /** A call Telecom holds: its last entry, its scope once added, and what our own operations asked. */
    internal class Live(var entry: JSONObject) {
        var scope: CallControlScope? = null
        val ended = CompletableDeferred<Unit>()
        val asked = HashSet<String>()
        var claim: ForegroundClaim? = null
        /** Disconnect cause of a list-driven end; null for an end initiated on Telecom's side. */
        var cause: Int? = null
        /** Notification button pressed before Telecom added the call, replayed once [scope] exists. */
        var pressed: String? = null
        /** Whether this call currently displays a standalone secondary ringing notification. */
        var secondaryNotification: Boolean = false
        /** Last mute value reported or requested so initial `isMuted = false` does not raise spurious `callmute`. */
        var lastSystemMuted: Boolean = false
    }

    internal class HostCall(
        val id: String,
        var entry: JSONObject,
        val data: String,
        val wakeId: String,
        var hydrated: Boolean = false,
        var synced: Boolean = false,
        var expiry: Runnable? = null,
        val settle: () -> Unit = {},
    )

    internal data class PendingWake(
        val id: String,
        val entry: JSONObject,
        val data: String,
        val wakeId: String,
        val settle: () -> Unit,
    )

    internal interface Sink {
        fun hydrate(entry: JSONObject)
        fun wake(call: JSONObject, data: String, wakeId: String, settled: () -> Unit)
        fun choice(id: String, choice: String)
        fun holdReplacement(held: Boolean)
        fun log(line: String)
    }

    internal val calls = LinkedHashMap<String, Live>()
    private val hostCalls = LinkedHashMap<String, HostCall>()
    private val pendingWakes = ArrayList<PendingWake>()
    private val pendingChoices = ArrayList<Pair<String, String>>()
    private val audioObservers = LinkedHashMap<Long, (CallAudioEvent) -> Unit>()
    private var nextObserverId = 0L
    private var nextWakeSeq = 0L
    private var sinkToken = 0L
    private var moduleSink: Sink? = null

    private val main = Handler(Looper.getMainLooper())
    private val work = CoroutineScope(SupervisorJob() + Executor { main.post(it) }.asCoroutineDispatcher())
    private var systemBackend: CallsBackend? = null
    private var hostApp: Context? = null

    /** Test hooks for deterministic Robolectric runs. */
    internal var backendForTest: CallsBackend? = null
    internal var foregroundForTest: ((Context) -> ForegroundServices)? = null
    internal var sessionStarterForTest: ((Context, (Boolean) -> Unit) -> Unit)? = null
    internal var fullScreenAllowedForTest: Boolean? = null

    private fun backend(app: Context): CallsBackend =
        backendForTest ?: systemBackend ?: SystemCallsBackend(app.applicationContext).also { systemBackend = it }

    private fun foregroundServices(app: Context, context: ExtensionContext? = null): ForegroundServices =
        foregroundForTest?.invoke(app) ?: context?.foregroundService ?: ForegroundServices.forHost(app, "calls")

    internal fun attach(sink: Sink): Long {
        sinkToken++
        moduleSink = sink
        flushToAttachedModule()
        return sinkToken
    }

    internal fun detach(token: Long) {
        if (token == sinkToken) moduleSink = null
    }

    /** Register a sticky Tier-3 call-audio observer, replaying active call scopes immediately on late attach. */
    internal fun observeAudio(handler: (CallAudioEvent) -> Unit): () -> Unit {
        val id = ++nextObserverId
        audioObservers[id] = handler
        for ((callId, live) in calls) {
            val scope = live.scope ?: continue
            if (live.entry.optString("state") == "connected") {
                handler(CallAudioEvent.Activated(callId, scope))
            }
        }
        return { audioObservers.remove(id) }
    }

    private fun notifyAudio(event: CallAudioEvent) {
        for (observer in audioObservers.values.toList()) observer(event)
    }

    private fun flushToAttachedModule() {
        val sink = moduleSink ?: return
        if (hasNonEndedCall()) sink.holdReplacement(true)
        // 1. Hydrate cold host-reported calls before wakes or person choices so the runner's list contains them.
        for (hc in hostCalls.values.toList()) {
            if (hc.hydrated) continue
            hc.hydrated = true
            sink.hydrate(JSONObject(hc.entry.toString()))
        }
        // 2. Deliver queued `callincoming` wakes.
        val wakes = pendingWakes.toList()
        pendingWakes.clear()
        for (w in wakes) sink.wake(JSONObject(w.entry.toString()), w.data, w.wakeId, w.settle)
        // 3. Replay choices made on the lock screen, notification, or headset before attach.
        val choices = pendingChoices.toList()
        pendingChoices.clear()
        for ((id, choice) in choices) sink.choice(id, choice)
        // Drop cold host records for calls that already ended before attach once hydrated and replayed.
        hostCalls.keys.filter { it !in calls }.forEach(hostCalls::remove)
    }

    // MARK: CallsPushCarrier (cold FCM `exact-call`, notification actions, activity resume)

    override fun deliverPush(app: Context, data: Map<String, String>, settled: () -> Unit) {
        val appContext = app.applicationContext
        val once = AtomicBoolean(false)
        val done = { if (once.compareAndSet(false, true)) settled() }
        val run = Runnable { deliverPushOnMain(appContext, data, done) }
        if (Looper.myLooper() == Looper.getMainLooper()) run.run() else main.post(run)
    }

    private fun deliverPushOnMain(app: Context, data: Map<String, String>, settle: () -> Unit) {
        hostApp = app
        val parsed = CallsPush.parsePayload(data)
        if (parsed == null) {
            log("calls: unusable FCM push (malformed exact-call payload)")
            settle()
            return
        }
        val existing = calls[parsed.id]
        if (existing != null && existing.entry.optString("state") != "ended") {
            log("calls: unusable FCM push (duplicate live call id ${parsed.id})")
            settle()
            return
        }
        val entry = JSONObject()
            .put("id", parsed.id)
            .put("handle", parsed.handle)
            .put("handleType", parsed.handleType)
            .put("displayName", parsed.displayName)
            .put("direction", "incoming")
            .put("video", parsed.video)
            .put("state", "ringing")
            .put("muted", false)
            .put("audio", false)
            .put("endedReason", JSONObject.NULL)
            .put("startedAt", System.currentTimeMillis())
            .put("connectedAt", JSONObject.NULL)
        val wakeId = "call-${++nextWakeSeq}-${parsed.id}"
        // FCM background exemption allows `phoneCall` alone (Android 14 forbids `microphone` from a push; D11/D12).
        val added = addCallInternal(
            app = app,
            id = parsed.id,
            entry = entry,
            origin = "wake",
            permit = ForegroundPermit.Push,
            allowMicrophoneNow = false,
            context = null,
        )
        if (!added) {
            settle()
            return
        }
        val expiry = Runnable { ringExpired(app, parsed.id) }
        val snapshot = JSONObject(entry.toString())
        val hc = HostCall(parsed.id, snapshot, parsed.data, wakeId, expiry = expiry, settle = settle)
        hostCalls[parsed.id] = hc
        main.postDelayed(expiry, parsed.expiryMs)
        pendingWakes += PendingWake(parsed.id, snapshot, parsed.data, wakeId, settle)
        reconcileLifecycle()
        if (moduleSink != null) {
            flushToAttachedModule()
        } else {
            log("calls: FCM call ${parsed.id} reported; booting headless session for callincoming")
            val startSession = sessionStarterForTest ?: { ctx, ready -> ExtensionContext.session(ctx, ready = ready) }
            startSession(app) { ready ->
                if (!ready) {
                    log("calls: headless session did not boot for ${parsed.id}")
                    pendingWakes.removeAll { it.id == parsed.id }
                    settle()
                }
            }
        }
    }

    private fun ringExpired(app: Context, id: String) {
        val hc = hostCalls[id] ?: return
        val live = calls[id] ?: return
        if (live.entry.optString("state") != "ringing") return
        log("calls: ringing timeout expired for $id; ending unanswered")
        hc.expiry = null
        live.entry.put("state", "ended").put("endedReason", "unanswered").put("audio", false)
        hc.settle()
        emitChoice(id, "failed")
        work.launch { ended(app, id, live, JSONObject().put("endedReason", "unanswered")) }
    }

    override fun notificationAction(app: Context, id: String, action: String) {
        val appContext = app.applicationContext
        val run = Runnable {
            hostApp = appContext
            val call = calls[id] ?: run {
                log("calls: $action for $id: no live call")
                return@Runnable
            }
            val scope = call.scope ?: run {
                call.pressed = action
                if (action == "answer") upgradeMicrophoneIfPermitted(appContext)
                return@Runnable
            }
            work.launch { press(appContext, id, call, scope, action) }
        }
        if (Looper.myLooper() == Looper.getMainLooper()) run.run() else main.post(run)
    }

    override fun onActivityResumed(app: Context) {
        hostApp = app.applicationContext
        upgradeMicrophoneIfPermitted(app.applicationContext)
    }

    /** Upgrade every live call claim lacking `microphone` once `RECORD_AUDIO` holds (D11: at activity resume or
     * notification Answer). */
    internal fun upgradeMicrophoneIfPermitted(app: Context) {
        if (calls.isEmpty()) return
        if (app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) return
        val fgs = foregroundServices(app)
        if (!fgs.declared("call", "microphone")) return
        for (live in calls.values) {
            if (live.entry.optString("state") == "ended") continue
            val claim = live.claim ?: continue
            if ("microphone" !in claim.types) claim.types(setOf("phoneCall", "microphone"))
        }
    }

    // MARK: Runner list synchronization (`exact:listed`)

    internal fun follow(app: Context, entries: JSONArray, cause: Cause, context: ExtensionContext) {
        hostApp = app.applicationContext
        val seen = HashSet<String>()
        for (i in 0 until entries.length()) {
            val e = entries.optJSONObject(i) ?: continue
            val id = e.optString("id").takeIf { it.isNotEmpty() } ?: continue
            val state = e.optString("state")
            seen += id
            hostCalls[id]?.let { hc ->
                hc.synced = true
                if (state != "ringing") {
                    hc.expiry?.let(main::removeCallbacks)
                    hc.expiry = null
                }
            }
            val call = calls[id]
            if (call == null) {
                if (state != "ended") {
                    val permit = if (context.visible) null else ForegroundPermit.NotificationAction
                    addCallInternal(app, id, e, cause.origin, permit, allowMicrophoneNow = true, context = context)
                }
                continue
            }
            val before = call.entry.optString("state")
            val changedMeta = metadataChanged(call.entry, e)
            call.entry = e
            if (changedMeta || state != before) refreshNotification(app, id, call)
            if (state == before) continue
            if (state == "ended") {
                work.launch { ended(app, id, call, e) }
                continue
            }
            val scope = call.scope ?: continue
            work.launch {
                when {
                    before == "ringing" && state == "connected" -> {
                        if (!call.asked.remove("answer-person")) {
                            holdOtherConnectedCalls(app, id)
                            val r = scope.answer(callType(e))
                            failed(id, "answer", r)
                            if (r is CallControlResult.Success) notifyAudio(CallAudioEvent.Activated(id, scope))
                        }
                    }
                    before == "held" && state == "connected" -> {
                        if (!call.asked.remove("unhold-person")) {
                            holdOtherConnectedCalls(app, id)
                            val r = scope.setActive()
                            failed(id, "setActive", r)
                            if (r is CallControlResult.Success) notifyAudio(CallAudioEvent.Activated(id, scope))
                        }
                    }
                    state == "held" -> {
                        if (!call.asked.remove("hold-person")) {
                            val r = scope.setInactive()
                            failed(id, "setInactive", r)
                            if (r is CallControlResult.Success) notifyAudio(CallAudioEvent.Deactivated(id))
                        }
                    }
                    state == "connected" -> {
                        holdOtherConnectedCalls(app, id)
                        val r = scope.setActive()
                        failed(id, "setActive", r)
                        if (r is CallControlResult.Success) notifyAudio(CallAudioEvent.Activated(id, scope))
                    }
                }
            }
        }
        // Entries removed from the runner's list have ended — except cold host-reported calls whose hydration has
        // not yet echoed back from the runner.
        for (id in calls.keys.filter { it !in seen }) {
            val hc = hostCalls[id]
            if (hc != null && !hc.synced) continue
            calls[id]?.let { call -> work.launch { ended(app, id, call, JSONObject().put("endedReason", "remote")) } }
        }
        reconcileLifecycle()
    }

    private fun metadataChanged(old: JSONObject, new: JSONObject): Boolean =
        old.optString("handle") != new.optString("handle") ||
            old.optString("handleType") != new.optString("handleType") ||
            old.optString("displayName") != new.optString("displayName") ||
            old.optBoolean("video") != new.optBoolean("video")

    private fun addCallInternal(
        app: Context,
        id: String,
        entry: JSONObject,
        origin: String,
        permit: ForegroundPermit?,
        allowMicrophoneNow: Boolean,
        context: ExtensionContext?,
    ): Boolean {
        val call = Live(entry)
        call.lastSystemMuted = entry.optBoolean("muted")
        val hadOtherCall = calls.isNotEmpty()
        calls[id] = call
        val incoming = entry.optString("direction") == "incoming"
        val fgs = foregroundServices(app, context)
        val micGranted = allowMicrophoneNow &&
            app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        val types = if (micGranted && fgs.declared("call", "microphone")) setOf("phoneCall", "microphone")
        else setOf("phoneCall")
        call.claim = fgs.claim(
            kind = "call",
            types = types,
            origin = origin,
            permit = permit,
            notification = { b -> style(app, b, id, call) },
            lost = { why ->
                log("calls: $id lost its service: $why")
                emitChoice(id, "failed")
            },
        )
        if (call.claim == null) {
            calls.remove(id)
            emitChoice(id, "failed")
            reconcileLifecycle()
            return false
        }
        // A second incoming call ringing while another call owns the service's foreground notification posts its own
        // notification with a full-screen intent so Android alerts for the new call (D11).
        if (hadOtherCall && incoming && entry.optString("state") == "ringing") {
            postSecondaryRinging(app, id, call)
        }
        val name = entry.optString("displayName").ifEmpty { entry.optString("handle") }
        val address = when (entry.optString("handleType")) {
            "phoneNumber" -> Uri.fromParts("tel", entry.optString("handle"), null)
            "emailAddress" -> Uri.fromParts("mailto", entry.optString("handle"), null)
            else -> Uri.fromParts("sip", entry.optString("handle"), null)
        }
        val attrs = CallAttributesCompat(
            name,
            address,
            if (incoming) CallAttributesCompat.DIRECTION_INCOMING else CallAttributesCompat.DIRECTION_OUTGOING,
            callType(entry),
            CallAttributesCompat.SUPPORTS_SET_INACTIVE,
        )
        val chosen = CallsModule.attributes?.invoke(attrs, entry)?.let {
            CallAttributesCompat(attrs.displayName, attrs.address, attrs.direction, attrs.callType, it.callCapabilities)
        } ?: attrs
        work.launch {
            try {
                backend(app).addCall(
                    chosen,
                    onAnswer = { _ ->
                        clearRingState(app, id, call)
                        holdOtherConnectedCalls(app, id)
                        call.asked += "answer-person"
                        call.entry.put("state", "connected")
                        refreshNotification(app, id, call)
                        call.scope?.let { notifyAudio(CallAudioEvent.Activated(id, it)) }
                        emitChoice(id, "answer")
                        reconcileLifecycle()
                    },
                    onDisconnect = { _ ->
                        if (calls.containsKey(id)) {
                            call.asked += "end-person"
                            emitChoice(id, "hangup")
                            ended(app, id, call, JSONObject().put("endedReason", "local"))
                        }
                    },
                    onSetActive = {
                        if (call.entry.optString("state") == "held") {
                            holdOtherConnectedCalls(app, id)
                            call.asked += "unhold-person"
                            call.entry.put("state", "connected")
                            refreshNotification(app, id, call)
                            call.scope?.let { notifyAudio(CallAudioEvent.Activated(id, it)) }
                            emitChoice(id, "unhold")
                        }
                    },
                    onSetInactive = {
                        if (call.entry.optString("state") == "connected") {
                            call.asked += "hold-person"
                            call.entry.put("state", "held")
                            refreshNotification(app, id, call)
                            notifyAudio(CallAudioEvent.Deactivated(id))
                            emitChoice(id, "hold")
                        }
                    },
                ) {
                    CallsModule.control?.invoke(this, entry)
                    val muteJob = work.launch {
                        this@addCall.isMuted.collect { muted ->
                            if (muted != call.lastSystemMuted) {
                                call.lastSystemMuted = muted
                                emitChoice(id, if (muted) "mute" else "unmute")
                            }
                        }
                    }
                    launch {
                        try {
                            added(app, id, call, this@addCall, incoming)
                            call.ended.await()
                        } finally {
                            muteJob.cancel()
                        }
                    }
                }
            } catch (x: Exception) {
                log("calls: $id not added: ${x.javaClass.simpleName}: ${x.message}")
                cancelSecondaryRinging(app, id, call)
                calls.remove(id)
                hostCalls.remove(id)?.let { hc ->
                    hc.expiry?.let(main::removeCallbacks)
                    hc.settle()
                }
                call.claim?.release()
                emitChoice(id, "failed")
                reconcileLifecycle()
            }
        }
        reconcileLifecycle()
        return true
    }

    /** Telecom added [call]: apply any list moves or notification presses that arrived before [scope] existed. */
    internal suspend fun added(app: Context, id: String, call: Live, scope: CallControlScope, incoming: Boolean) {
        call.scope = scope
        if (call.ended.isCompleted) {
            call.cause?.let { scope.disconnect(DisconnectCause(it)) }
            return
        }
        call.pressed?.let { what -> call.pressed = null; return press(app, id, call, scope, what) }
        // Re-post the CallStyle notification once Telecom tracks the call: without POST_NOTIFICATIONS
        // (D11), Android 13+ only exempts CallStyle notifications while Telecom holds a live call for
        // this package, so an initial startForeground that raced ahead of CallsManager.addCall is
        // silently dropped until refreshed.
        work.launch {
            if (calls[id] === call && !call.ended.isCompleted) refreshNotification(app, id, call)
        }
        val state = call.entry.optString("state")
        if (state != "connected" && state != "held") return
        val result = if (incoming) scope.answer(callType(call.entry)) else scope.setActive()
        failed(id, if (incoming) "answer" else "setActive", result)
        if (result is CallControlResult.Success) {
            if (state == "held") failed(id, "setInactive", scope.setInactive())
            else notifyAudio(CallAudioEvent.Activated(id, scope))
        }
    }

    private suspend fun holdOtherConnectedCalls(app: Context, exceptId: String) {
        for ((otherId, other) in calls.entries.toList()) {
            if (otherId == exceptId || other.entry.optString("state") != "connected") continue
            other.asked += "hold-person"
            other.entry.put("state", "held")
            other.scope?.setInactive()
            refreshNotification(app, otherId, other)
            notifyAudio(CallAudioEvent.Deactivated(otherId))
            emitChoice(otherId, "hold")
        }
    }

    private suspend fun press(app: Context, id: String, call: Live, scope: CallControlScope, what: String) {
        when (what) {
            "answer" -> {
                clearRingState(app, id, call)
                holdOtherConnectedCalls(app, id)
                upgradeMicrophoneIfPermitted(app)
                val r = scope.answer(callType(call.entry))
                if (r is CallControlResult.Success) {
                    call.asked += "answer-person"
                    call.entry.put("state", "connected")
                    refreshNotification(app, id, call)
                    notifyAudio(CallAudioEvent.Activated(id, scope))
                    emitChoice(id, "answer")
                } else {
                    failed(id, "answer", r)
                }
                reconcileLifecycle()
            }
            "decline", "hangup" -> {
                clearRingState(app, id, call)
                call.asked += "end-person"
                scope.disconnect(DisconnectCause(if (what == "decline") DisconnectCause.REJECTED else DisconnectCause.LOCAL))
                emitChoice(id, "hangup")
                ended(app, id, call, JSONObject().put("endedReason", if (what == "decline") "declined" else "local"))
            }
        }
    }

    private suspend fun ended(app: Context, id: String, call: Live, e: JSONObject) {
        clearRingState(app, id, call)
        val removed = calls.remove(id)
        hostCalls[id]?.let { hc ->
            hc.expiry?.let(main::removeCallbacks)
            hc.expiry = null
            hc.settle()
            // Keep an un-hydrated cold host record until attach so `flushToAttachedModule` hydrates the entry
            // before replaying any pre-attach `hangup`/`failed` choice.
            if (hc.hydrated) hostCalls.remove(id)
        }
        if (hostCalls[id] == null) pendingWakes.removeAll { it.id == id }
        if (!call.asked.remove("end-person")) {
            val cause = when (e.optString("endedReason")) {
                "local" -> DisconnectCause.LOCAL
                "declined" -> DisconnectCause.REJECTED
                "remote" -> DisconnectCause.REMOTE
                "unanswered" -> DisconnectCause.MISSED
                "answeredElsewhere", "declinedElsewhere" -> DisconnectCause.ANSWERED_ELSEWHERE
                else -> DisconnectCause.ERROR
            }
            call.cause = cause
            call.scope?.disconnect(DisconnectCause(cause))
        }
        if (removed != null) notifyAudio(CallAudioEvent.Deactivated(id))
        call.ended.complete(Unit)
        call.claim?.release()
        // If another ringing call was showing a secondary notification and is now the primary call, drop its duplicate.
        calls.entries.firstOrNull()?.let { (firstId, firstCall) ->
            if (firstCall.secondaryNotification) {
                cancelSecondaryRinging(app, firstId, firstCall)
                firstCall.claim?.update { b -> style(app, b, firstId, firstCall) }
            }
        }
        reconcileLifecycle()
    }

    private fun clearRingState(app: Context, id: String, call: Live) {
        hostCalls[id]?.let { hc ->
            hc.expiry?.let(main::removeCallbacks)
            hc.expiry = null
        }
        cancelSecondaryRinging(app, id, call)
    }

    private fun refreshNotification(app: Context, id: String, call: Live) {
        if (call.secondaryNotification) {
            if (call.entry.optString("state") == "ringing" && calls.keys.firstOrNull() != id) {
                postSecondaryRinging(app, id, call)
            } else {
                cancelSecondaryRinging(app, id, call)
            }
        }
        call.claim?.update { b -> style(app, b, id, call) }
    }

    private fun postSecondaryRinging(app: Context, id: String, call: Live) {
        val manager = app.getSystemService(NotificationManager::class.java) ?: return
        val channel = ForegroundServices.ensureChannel(app, "call")
        val icon = app.applicationInfo.icon.takeIf { it != 0 } ?: android.R.drawable.ic_btn_speak_now
        val launch = app.packageManager.getLaunchIntentForPackage(app.packageName)
            ?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val tap = launch?.let {
            PendingIntent.getActivity(app, ("$id:tap").hashCode(), it, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        }
        val title = call.entry.optString("displayName").ifEmpty { call.entry.optString("handle") }
        val builder = Notification.Builder(app, channel)
            .setSmallIcon(icon)
            .setContentTitle(title)
            .setOngoing(true)
            .setContentIntent(tap)
        style(app, builder, id, call)
        call.secondaryNotification = true
        manager.notify(secondaryTag(id), secondaryId(id), builder.build())
    }

    private fun cancelSecondaryRinging(app: Context, id: String, call: Live) {
        if (!call.secondaryNotification) return
        call.secondaryNotification = false
        app.getSystemService(NotificationManager::class.java)?.cancel(secondaryTag(id), secondaryId(id))
    }

    private fun secondaryTag(id: String) = "exact.call.ringing.$id"
    private fun secondaryId(id: String) = 0x45584400 or (id.hashCode() and 0xff)

    /** The call's `CallStyle` (D11), after the host's parts of the service's notification. */
    internal fun style(app: Context, b: Notification.Builder, id: String, call: Live) {
        val e = call.entry
        val caller = e.optString("displayName").ifEmpty { e.optString("handle") }
        if (caller.isNotEmpty()) b.setContentTitle(caller)
        b.setCategory(Notification.CATEGORY_CALL)
        if (Build.VERSION.SDK_INT >= 31) {
            val person = Person.Builder()
                .setName(caller)
                .setImportant(true)
                .build()
            val ringing = e.optString("state") == "ringing"
            b.setStyle(
                if (ringing) Notification.CallStyle.forIncomingCall(person, broadcastAction(app, id, "decline"), answerAction(app, id))
                else Notification.CallStyle.forOngoingCall(person, broadcastAction(app, id, "hangup")),
            )
            if (ringing) {
                val manager = app.getSystemService(NotificationManager::class.java)
                val allowed = fullScreenAllowedForTest ?: (Build.VERSION.SDK_INT < 34 || manager?.canUseFullScreenIntent() == true)
                val launch = app.packageManager.getLaunchIntentForPackage(app.packageName)
                    ?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                if (allowed && launch != null) {
                    val fsi = PendingIntent.getActivity(
                        app,
                        ("$id:fsi").hashCode(),
                        launch,
                        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                    )
                    b.setFullScreenIntent(fsi, true)
                }
            }
        }
        CallsModule.notification?.invoke(b, e)
    }

    private fun answerAction(app: Context, id: String): PendingIntent =
        PendingIntent.getActivity(
            app,
            ("$id:answer").hashCode(),
            CallsPush.answerIntent(app, id),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

    private fun broadcastAction(app: Context, id: String, what: String): PendingIntent =
        PendingIntent.getBroadcast(
            app,
            ("$id:$what").hashCode(),
            Intent(app, CallActionReceiver::class.java).setAction("exact.calls.$what").putExtra("id", id),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

    private fun callType(e: JSONObject) =
        if (e.optBoolean("video")) CallAttributesCompat.CALL_TYPE_VIDEO_CALL else CallAttributesCompat.CALL_TYPE_AUDIO_CALL

    private fun failed(id: String, what: String, result: CallControlResult) {
        if (result is CallControlResult.Success) return
        log("calls: $id $what refused by Telecom: $result")
        emitChoice(id, "failed")
    }

    private fun emitChoice(id: String, choice: String) {
        val sink = moduleSink
        if (sink != null) sink.choice(id, choice) else pendingChoices += id to choice
    }

    private fun log(line: String) {
        moduleSink?.log(line)
        Log.i("exact", line)
    }

    private fun hasNonEndedCall(): Boolean = calls.values.any { it.entry.optString("state") != "ended" }
    private fun hasRingingCall(): Boolean = calls.values.any { it.entry.optString("state") == "ringing" }

    private fun reconcileLifecycle() {
        val alive = hasNonEndedCall()
        moduleSink?.holdReplacement(alive)
        CallsPush.setRinging(hasRingingCall())
    }

    internal fun resetForTest() {
        val app = hostApp
        for (hc in hostCalls.values) {
            hc.expiry?.let(main::removeCallbacks)
            hc.settle()
        }
        for ((id, live) in calls.entries.toList()) {
            if (app != null) cancelSecondaryRinging(app, id, live)
            live.ended.complete(Unit)
            live.claim?.release()
        }
        calls.clear()
        hostCalls.clear()
        pendingWakes.clear()
        pendingChoices.clear()
        audioObservers.clear()
        moduleSink = null
        backendForTest = null
        foregroundForTest = null
        sessionStarterForTest = null
        fullScreenAllowedForTest = null
        systemBackend = null
        hostApp = null
        CallsPush.setRinging(false)
    }
}
