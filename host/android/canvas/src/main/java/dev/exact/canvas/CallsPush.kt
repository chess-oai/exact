package dev.exact.canvas

import android.app.Activity
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import android.util.Log
import org.json.JSONObject

/** Parsed `exact-call` incoming-call push envelope, shared with iOS PushKit (LLP 1133.033 D12). */
data class CallPushPayload(
    val id: String,
    val handle: String,
    val handleType: String,
    val displayName: String,
    val video: Boolean,
    val expiryMs: Long,
    val data: String,
)

/** Host-side calls carrier hook implemented by `@exact/calls` and wired into `ExactExtensions` so a cold FCM
 * delivery reaches Telecom and `ForegroundService.Call` before the session boots (LLP 1133.033 D12). */
interface CallsPushCarrier {
    fun deliverPush(app: Context, data: Map<String, String>, settled: () -> Unit)
    fun notificationAction(app: Context, id: String, action: String)
    fun onActivityResumed(app: Context)
}

/** FCM token provider for `@exact/calls` `callsPushSubscription()` under `device.calls-push` (LLP 1133.033 D12). */
interface CallsPushTokenProvider {
    fun cached(app: Context): Pair<String, String>?
    fun requestSubscription(app: Context, done: (token: String?, installationId: String?, failure: String?) -> Unit)
}

/**
 * Host bridge between FCM messaging services (`@exact/push` or `@exact/calls`), [ExactActivity] lock-screen and
 * notification Answer handling, and `@exact/calls`'s process-wide Telecom carrier (LLP 1133.033 D11, D12).
 * Keeps `:canvas` free of Firebase and Core-Telecom dependencies for apps that do not bind them.
 */
object CallsPush {
    const val META_CALLS_PUSH = "dev.exact.calls_push"
    const val ACTION_EXTRA = "dev.exact.call.action"
    const val ID_EXTRA = "dev.exact.call.id"

    private const val PREFS = "exact.calls.push"
    private const val KEY_TOKEN = "token"
    private const val KEY_INSTALLATION_ID = "installationId"
    private const val DEFAULT_RING_EXPIRY_MS = 60_000L
    private const val MIN_RING_EXPIRY_MS = 5_000L
    private const val MAX_RING_EXPIRY_MS = 180_000L

    private val main = Handler(Looper.getMainLooper())

    /** Test overrides for deterministic Robolectric coverage without a generated `ExactExtensions` roster. */
    @Volatile var carrierForTest: CallsPushCarrier? = null
    @Volatile var tokenProviderForTest: CallsPushTokenProvider? = null
    @Volatile var grantedOverrideForTest: Boolean? = null

    /** Whether any incoming call is ringing now; [ExactActivity] mirrors this into `showWhenLocked`/`turnScreenOn`. */
    @Volatile var ringing: Boolean = false
        private set

    /** Main-thread listener set by `@exact/calls` to announce `calls.callsPushSubscription` updates. */
    @Volatile var onTokenChanged: (() -> Unit)? = null

    fun carrier(): CallsPushCarrier? = carrierForTest ?: Extensions.callsCarrier()
    fun tokenProvider(): CallsPushTokenProvider? = tokenProviderForTest ?: Extensions.callsPushToken()

    /** Whether an FCM data map carries an `exact-call` envelope. */
    fun isCallPayload(data: Map<String, String>): Boolean = data.containsKey("exact-call")

    /** Whether this APK was built with `device.calls-push` granted (`dev.exact.calls_push` meta-data). */
    fun isGranted(app: Context): Boolean {
        grantedOverrideForTest?.let { return it }
        return try {
            app.packageManager.getApplicationInfo(app.packageName, PackageManager.GET_META_DATA)
                .metaData?.getBoolean(META_CALLS_PUSH, false) == true
        } catch (_: Exception) {
            false
        }
    }

    /** Parse the `exact-call` envelope from an FCM data map, matching iOS `CallsCarrier.parseVoIPPayload`. */
    fun parsePayload(data: Map<String, String>): CallPushPayload? {
        val raw = data["exact-call"] ?: return null
        val call = try { JSONObject(raw) } catch (_: Exception) { return null }
        val id = (call.opt("id") as? String)?.takeIf { it.isNotEmpty() } ?: return null
        val handle = call.opt("handle") as? String ?: return null
        val handleType = when (call.opt("handleType") as? String) {
            "phoneNumber" -> "phoneNumber"
            "emailAddress" -> "emailAddress"
            else -> "generic"
        }
        val displayName = call.opt("displayName") as? String ?: ""
        val video = call.opt("video") as? Boolean ?: false
        val expiryMs = (call.opt("expiry") as? Number)?.toLong()
            ?.coerceIn(MIN_RING_EXPIRY_MS, MAX_RING_EXPIRY_MS) ?: DEFAULT_RING_EXPIRY_MS
        val extra = if (call.has("data") && !call.isNull("data")) {
            val value = call.opt("data")
            if (value is String) value else value?.toString() ?: ""
        } else {
            data["data"] ?: ""
        }
        return CallPushPayload(id, handle, handleType, displayName, video, expiryMs, extra)
    }

    /** Route an incoming FCM `exact-call` message to `@exact/calls`'s carrier. Safe to call from FCM's worker thread. */
    fun deliver(app: Context, data: Map<String, String>, settled: () -> Unit) {
        val host = carrier()
        if (host == null) {
            Log.i("exact", "calls: exact-call push dropped: no calls carrier bound")
            settled()
            return
        }
        host.deliverPush(app.applicationContext, data, settled)
    }

    /** Explicit activity intent targeting the unexported `.Notify` alias for the incoming call's Answer button
     * (LLP 1133.033 D11: direct activity PendingIntent avoids Android 12+ notification trampolines). */
    fun answerIntent(app: Context, id: String): Intent =
        Intent().setComponent(ComponentName(app.packageName, Activations.ALIAS))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .setIdentifier("exact-call-answer/$id")
            .putExtra(ACTION_EXTRA, "answer")
            .putExtra(ID_EXTRA, id)

    /** Consume a call Answer intent delivered to [ExactActivity] via `.Notify`. */
    internal fun receiveIntent(activity: Activity, intent: Intent): Boolean {
        val action = intent.getStringExtra(ACTION_EXTRA) ?: return false
        val id = intent.getStringExtra(ID_EXTRA)
        intent.removeExtra(ACTION_EXTRA)
        intent.removeExtra(ID_EXTRA)
        if (!Activations.aliased(intent) || id.isNullOrEmpty()) {
            Log.i("exact", "calls: dropped $action intent that did not arrive through the app's own notification")
            return true
        }
        carrier()?.notificationAction(activity.applicationContext, id, action)
        return true
    }

    /** Toggle lock-screen visibility (`setShowWhenLocked` / `setTurnScreenOn`) while a call rings (D11). */
    fun setRinging(active: Boolean) {
        ringing = active
        val apply = Runnable { Exact.reader?.get()?.applyCallLockScreen(active) }
        if (Looper.myLooper() == Looper.getMainLooper()) apply.run() else main.post(apply)
    }

    internal fun onActivityResumed(app: Context) {
        carrier()?.onActivityResumed(app.applicationContext)
    }

    fun savedSubscription(app: Context): Pair<String, String>? {
        val prefs = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val token = prefs.getString(KEY_TOKEN, null)?.takeIf { it.isNotEmpty() } ?: return null
        val id = prefs.getString(KEY_INSTALLATION_ID, null)?.takeIf { it.isNotEmpty() } ?: return null
        return token to id
    }

    fun saveSubscription(app: Context, token: String, installationId: String) {
        app.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putString(KEY_TOKEN, token)
            .putString(KEY_INSTALLATION_ID, installationId)
            .apply()
    }

    fun tokenRotated(app: Context, token: String) {
        if (token.isEmpty()) return
        val prefs = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val previous = prefs.getString(KEY_TOKEN, null)
        prefs.edit().putString(KEY_TOKEN, token).apply()
        if (token != previous && isGranted(app)) {
            val notify = Runnable { onTokenChanged?.invoke() }
            if (Looper.myLooper() == Looper.getMainLooper()) notify.run() else main.post(notify)
        }
    }

    fun resetForTest() {
        carrierForTest = null
        tokenProviderForTest = null
        grantedOverrideForTest = null
        ringing = false
        onTokenChanged = null
    }
}
