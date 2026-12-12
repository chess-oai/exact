// @exact/calls on Android (LLP 1133.033 D9, D11, D12, D15, D19): thin module over
// [CallsCarrier], the process-wide Core-Telecom carrier that survives cold FCM
// `exact-call` wakes before JS boots. The runner keeps the call list and hands it
// here (`exact:listed`, Charlie's 2026-10-27 ruling); this module attaches to
// [CallsCarrier], hydrates any cold host-reported call (`exact-hydrate:`), raises
// `callincoming(call, data)`, relays person choices (`exact-choice:`), exposes
// `callsPushSubscription()`, and forwards Tier-3 hatches including the sticky
// synchronous [callAudio] observer. Under the agent nothing registers (D15), and
// the runner's substitute is the call.
package exact.calls

import android.app.Notification
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.core.telecom.CallAttributesCompat
import androidx.core.telecom.CallControlScope
import dev.exact.canvas.CallsPush
import dev.exact.canvas.Cause
import dev.exact.canvas.ExactExtension
import dev.exact.canvas.ExtensionContext
import org.json.JSONArray
import org.json.JSONObject
import java.lang.ref.WeakReference

class CallsModule(context: ExtensionContext) : ExactExtension(context) {
    companion object {
        /** The live session's module, kept for tests and diagnostics. */
        @Volatile internal var live: WeakReference<CallsModule>? = null

        /** Tier-3 access hatches (D15). */
        /** Each call's attributes before `addCall`, replaced by what it returns: the display name, address, direction
         * and type are the module's, its capabilities the app's to add. */
        @JvmStatic var attributes: ((CallAttributesCompat, JSONObject) -> CallAttributesCompat)? = null
        @JvmStatic var control: ((CallControlScope, JSONObject) -> Unit)? = null
        @JvmStatic var notification: ((Notification.Builder, JSONObject) -> Unit)? = null

        /** Sticky synchronous Tier-3 call-audio observer backed by [CallsCarrier]. Replays [CallAudioEvent.Activated]
         * immediately on late attachment when a call is already active. */
        @JvmStatic fun callAudio(handler: (CallAudioEvent) -> Unit): () -> Unit = CallsCarrier.observeAudio(handler)
    }

    internal typealias Live = CallsCarrier.Live

    /** Direct view of the carrier's live calls map (preserved for existing unit tests). */
    internal val calls: LinkedHashMap<String, Live> = CallsCarrier.calls

    private var carrierToken: Long? = null
    private var saidSubscription: String? = null
    private var subscriptionRequested = false

    private val sink = object : CallsCarrier.Sink {
        override fun hydrate(entry: JSONObject) {
            val body = JSONObject()
                .put("extension", "calls")
                .put("state", "calls")
                .put("source", "reportIncomingCall")
                .put("entry", entry)
            context.changed("exact-hydrate:$body")
        }

        override fun wake(call: JSONObject, data: String, wakeId: String, settled: () -> Unit) {
            context.wake("callincoming", JSONArray().put(call).put(data), wakeId) { settled() }
        }

        override fun choice(id: String, choice: String) {
            choose(id, choice)
        }

        override fun holdReplacement(held: Boolean) {
            context.holdReplacement(held, "calls")
        }

        override fun log(line: String) {
            context.log(line)
        }
    }

    init {
        if (!context.agent) {
            live = WeakReference(this)
            carrierToken = CallsCarrier.attach(sink)
            CallsPush.onTokenChanged = { announceSubscription() }
        }
    }

    override fun later(name: String, args: JSONObject, reply: (JSONObject) -> Unit) =
        later(name, args, null, Cause.none, reply)

    override fun later(name: String, args: JSONObject, preferred: Any?, cause: Cause, reply: (JSONObject) -> Unit) {
        when (name) {
            "exact:listed" -> {
                if (!context.agent) CallsCarrier.follow(context.application, args.optJSONArray("entries") ?: JSONArray(), cause, context)
                reply(JSONObject())
            }
            "callsStatus", "callsStatusSync" ->
                reply(JSONObject().put("available", true).put("systemUI", !context.agent))
            "callsPushSubscription" -> readPushSubscription(reply)
            // The list's names are the runner's (`declared/handed.rs`), never sent here.
            else -> reply(JSONObject().put("error", "NotSupportedError"))
        }
    }

    override fun resumed() {
        if (!context.agent) CallsCarrier.onActivityResumed(context.application)
    }

    override fun destroy(done: () -> Unit) {
        carrierToken?.let(CallsCarrier::detach)
        carrierToken = null
        if (live?.get() === this) {
            live = null
            CallsPush.onTokenChanged = null
        }
        context.holdReplacement(false, "calls")
        done()
    }

    private fun readPushSubscription(reply: (JSONObject) -> Unit) {
        val app = context.application
        if (context.agent || !CallsPush.isGranted(app)) {
            saidSubscription = null
            return reply(JSONObject().put("exact:answer", JSONObject.NULL))
        }
        val provider = CallsPush.tokenProvider()
        val cached = provider?.cached(app) ?: CallsPush.savedSubscription(app)
        if (cached != null) {
            val sub = subscriptionJson(app, cached.first, cached.second)
            saidSubscription = sub.toString()
            return reply(JSONObject().put("exact:answer", sub))
        }
        if (provider != null && !subscriptionRequested) {
            subscriptionRequested = true
            provider.requestSubscription(app) { token, installationId, failure ->
                subscriptionRequested = false
                if (token != null && installationId != null) {
                    CallsPush.saveSubscription(app, token, installationId)
                    announceSubscription()
                } else if (failure != null) {
                    context.log("calls: $failure")
                }
            }
        }
        saidSubscription = null
        reply(JSONObject().put("exact:answer", JSONObject.NULL))
    }

    private fun announceSubscription() {
        val app = context.application
        if (context.agent || !CallsPush.isGranted(app)) return
        val cached = CallsPush.tokenProvider()?.cached(app) ?: CallsPush.savedSubscription(app)
        val value = cached?.let { subscriptionJson(app, it.first, it.second).toString() }
        if (value != saidSubscription) {
            saidSubscription = value
            context.changed("calls.callsPushSubscription")
        }
    }

    private fun subscriptionJson(app: Context, token: String, installationId: String): JSONObject =
        JSONObject().put("token", token).put("appId", app.packageName).put("installationId", installationId)

    /** The person's act, as the list's declared choice. */
    internal fun choose(id: String, choice: String) {
        Log.i("exact", "calls: $id $choice (the system's surface)")
        context.changed(
            "exact-choice:" + JSONObject()
                .put("extension", "calls")
                .put("state", "calls")
                .put("key", id)
                .put("choice", choice),
        )
    }

    internal suspend fun added(id: String, call: Live, scope: CallControlScope, incoming: Boolean) =
        CallsCarrier.added(context.application, id, call, scope, incoming)

    internal fun notificationAction(id: String, what: String) =
        CallsCarrier.notificationAction(context.application, id, what)
}

/** The call notification's background buttons (`exact.calls.decline`, `hangup`), sent by explicit intent, so its
 * manifest entry names no action. Routes directly to [CallsCarrier] so taps work even before JS boots. */
class CallActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getStringExtra("id") ?: return
        val what = intent.action?.removePrefix("exact.calls.") ?: return
        CallsCarrier.notificationAction(context.applicationContext, id, what)
    }
}
