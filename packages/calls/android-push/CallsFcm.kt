// Firebase Cloud Messaging token registration for `@exact/calls` under `device.calls-push`
// (LLP 1133.033 D12; expo/exact#2348). Compiled only when the app grants `device.calls-push`,
// keeping Firebase out of apps that use `device.calls` alone. Never requires `POST_NOTIFICATIONS`.
package exact.calls

import android.content.Context
import android.os.Handler
import android.os.Looper
import com.google.android.gms.common.ConnectionResult
import com.google.android.gms.common.GoogleApiAvailability
import com.google.firebase.FirebaseApp
import com.google.firebase.installations.FirebaseInstallations
import com.google.firebase.messaging.FirebaseMessaging
import dev.exact.canvas.CallsPush
import dev.exact.canvas.CallsPushTokenProvider

object CallsFcm : CallsPushTokenProvider {
    private const val WAIT_MS = 60_000L
    private val main = Handler(Looper.getMainLooper())
    private val waiting = mutableListOf<(String?, String?, String?) -> Unit>()
    private var registration = 0
    private var asked = false

    fun firebase(app: Context): FirebaseApp? =
        FirebaseApp.getApps(app).firstOrNull() ?: FirebaseApp.initializeApp(app)

    override fun cached(app: Context): Pair<String, String>? {
        CallsPush.savedSubscription(app)?.let { return it }
        // Reuse a token/installationId already persisted by `@exact/push` when both packages are bound.
        val pushPrefs = app.getSharedPreferences("exact.push", Context.MODE_PRIVATE)
        val token = pushPrefs.getString("token", null)?.takeIf { it.isNotEmpty() } ?: return null
        val fid = pushPrefs.getString("installationId", null)?.takeIf { it.isNotEmpty() } ?: return null
        CallsPush.saveSubscription(app, token, fid)
        return token to fid
    }

    override fun requestSubscription(app: Context, done: (token: String?, installationId: String?, failure: String?) -> Unit) {
        val appContext = app.applicationContext
        val unavailable = when {
            firebase(appContext) == null -> "this build has no google-services.json with a client for ${appContext.packageName}"
            GoogleApiAvailability.getInstance().isGooglePlayServicesAvailable(appContext) != ConnectionResult.SUCCESS ->
                "this device has no Google Play services"
            else -> null
        }
        if (unavailable != null) return done(null, null, unavailable)
        if (asked && waiting.isEmpty()) cached(appContext)?.let { return done(it.first, it.second, null) }
        waiting += done
        if (waiting.size > 1) return
        asked = true
        val attempt = ++registration
        val timeout = Runnable { complete(attempt, null, null, "FCM did not register calls push within a minute") }
        main.postDelayed(timeout, WAIT_MS)
        FirebaseMessaging.getInstance().token.addOnCompleteListener { tokenTask ->
            if (attempt != registration) return@addOnCompleteListener
            if (!tokenTask.isSuccessful) {
                main.removeCallbacks(timeout)
                complete(attempt, null, null, tokenTask.exception?.message ?: "FCM did not register calls push")
            } else {
                FirebaseInstallations.getInstance().id.addOnCompleteListener installation@{ idTask ->
                    if (attempt != registration) return@installation
                    main.removeCallbacks(timeout)
                    if (!idTask.isSuccessful) {
                        complete(attempt, null, null, idTask.exception?.message ?: "Firebase has no installation ID")
                    } else {
                        val token = tokenTask.result
                        val fid = idTask.result
                        CallsPush.saveSubscription(appContext, token, fid)
                        complete(attempt, token, fid, null)
                    }
                }
            }
        }
    }

    private fun complete(attempt: Int, token: String?, installationId: String?, failure: String?) {
        if (attempt != registration) return
        registration++
        if (failure != null) asked = false
        waiting.toList().also { waiting.clear() }.forEach { it(token, installationId, failure) }
    }

    internal fun resetForTest() {
        registration++
        asked = false
        waiting.clear()
    }
}
