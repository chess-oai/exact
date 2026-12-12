// Standalone Firebase messaging service for apps that grant `device.calls-push`
// without `@exact/push` (LLP 1133.033 D12; expo/exact#2348). When `@exact/push`
// is also bound, its single `PushService` handles both push and `exact-call`
// deliveries so the manifest never registers two `MESSAGING_EVENT` services.
package exact.calls

import android.os.Handler
import android.os.Looper
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import dev.exact.canvas.CallsPush
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class CallsPushService : FirebaseMessagingService() {
    override fun onCreate() {
        CallsFcm.firebase(applicationContext)
        super.onCreate()
    }

    @Suppress("OVERRIDE_DEPRECATION")
    override fun onNewToken(token: String) {
        val app = applicationContext
        Handler(Looper.getMainLooper()).post { CallsPush.tokenRotated(app, token) }
    }

    override fun onMessageReceived(message: RemoteMessage) {
        if (message.notification != null) return
        val app = applicationContext
        if (!CallsPush.isCallPayload(message.data) || !CallsPush.isGranted(app)) return
        val ended = CountDownLatch(1)
        CallsPush.deliver(app, message.data) { ended.countDown() }
        try { ended.await(10, TimeUnit.SECONDS) }
        catch (_: InterruptedException) { Thread.currentThread().interrupt() }
    }
}
