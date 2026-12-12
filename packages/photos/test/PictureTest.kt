package exact.photos

import android.content.ContentProvider
import android.content.ContentResolver
import android.content.ContentValues
import android.content.Intent
import android.database.MatrixCursor
import android.graphics.Point
import android.net.Uri
import android.os.Bundle
import android.os.CancellationSignal
import android.provider.MediaStore
import android.util.Size
import dev.exact.canvas.Exact
import dev.exact.canvas.ExactExtension
import dev.exact.canvas.ExtensionContext
import dev.exact.canvas.Extensions
import dev.exact.canvas.Native
import dev.exact.canvas.Owner
import dev.exact.canvas.PictureCancellation
import dev.exact.canvas.PictureCancels
import dev.exact.canvas.Requests
import java.io.FileNotFoundException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements

/** The size a photo's picture is fetched at follows the photo as it is shown, turned by its orientation. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], manifest = Config.NONE, shadows = [PictureTest.Host::class])
class PictureTest {
    @Implements(Native::class, isInAndroidSdk = false)
    class Host {
        companion object {
            val pictureReplies = java.util.Collections.synchronizedList(ArrayList<Pair<Int, String?>>())
            @Volatile var onPictureReply: ((Int, String?) -> Unit)? = null
            @JvmStatic @Implementation fun __staticInitializer__() {}
            @JvmStatic @Implementation fun underAgent(name: String) = false
            @JvmStatic @Implementation fun changed(topic: String) {}
            @JvmStatic @Implementation fun pictureChanged(source: String, revoked: Boolean) {}
            @JvmStatic @Implementation fun picture(
                id: Int,
                bitmap: android.graphics.Bitmap?,
                naturalWidth: Int,
                naturalHeight: Int,
                error: String?,
            ) {
                pictureReplies += id to error
                onPictureReply?.invoke(id, error)
            }
            @JvmStatic @Implementation fun answer(id: Int, answer: String?) {}
            @JvmStatic @Implementation fun background(busy: Boolean) = -1.0
            @JvmStatic @Implementation fun frame(vsync: Boolean): IntArray? = null
            @JvmStatic @Implementation fun scrollers(): IntArray? = null
            @JvmStatic @Implementation fun fields(): IntArray? = null
            @JvmStatic @Implementation fun bars(): IntArray? = null
            @JvmStatic @Implementation fun chrome(): IntArray? = null
            @JvmStatic @Implementation fun animating(): Boolean = false
            @JvmStatic @Implementation fun animating(vsyncOnly: Boolean): Boolean = false
            @JvmStatic @Implementation fun nextDue(): Double = -1.0
            @JvmStatic @Implementation fun owed(): Boolean = false
            @JvmStatic @Implementation fun timerHeld(): Int = 0
            @JvmStatic @Implementation fun requests(): IntArray? = null
            @JvmStatic @Implementation fun timerObservation(scrolling: Boolean, sampling: Boolean, applying: Boolean, draw: Boolean) = false
        }
    }

    /** A media provider with one photo, its [row] the stored width, height and orientation, which notes the URIs and thumbnail size asked
     * of it and has no file to give. */
    class Media : ContentProvider() {
        companion object {
            var row = arrayOf<Any>(4000, 3000, 0)
            var asked: Size? = null
            var throwCancelledOnQuery = false
            var cancelQuerySignalOnThrow = false
            @Volatile var blockUri: Uri? = null
            @Volatile var queryEntered: CountDownLatch? = null
            @Volatile var providerCancelled: CountDownLatch? = null
            val queriedUris = java.util.Collections.synchronizedList(ArrayList<Uri>())
            val thumbnailUris = java.util.Collections.synchronizedList(ArrayList<Uri>())
            fun reset(width: Int, height: Int, orientation: Int) {
                row = arrayOf(width, height, orientation)
                asked = null
                throwCancelledOnQuery = false
                cancelQuerySignalOnThrow = false
                blockUri = null
                queryEntered = null
                providerCancelled = null
                queriedUris.clear()
                thumbnailUris.clear()
            }
        }
        override fun onCreate() = true
        override fun call(method: String, arg: String?, extras: Bundle?) = Bundle().apply { putString(Intent.EXTRA_TEXT, "1") }
        override fun query(uri: Uri, projection: Array<String>?, selection: String?, args: Array<String>?, order: String?, cancellationSignal: CancellationSignal?): MatrixCursor {
            queriedUris.add(uri)
            if (uri == blockUri) {
                val cancelled = providerCancelled!!
                cancellationSignal?.setOnCancelListener { cancelled.countDown() }
                queryEntered?.countDown()
                if (cancellationSignal?.isCanceled == true) cancelled.countDown()
                if (cancelled.await(5, TimeUnit.SECONDS)) throw android.os.OperationCanceledException("host cancelled active query")
                throw IllegalStateException("active query was not cancelled")
            }
            if (throwCancelledOnQuery) {
                if (cancelQuerySignalOnThrow) cancellationSignal?.cancel()
                throw android.os.OperationCanceledException("provider aborted query")
            }
            return query(uri, projection, selection, args, order)
        }
        override fun query(uri: Uri, projection: Array<String>?, selection: String?, args: Array<String>?, order: String?): MatrixCursor {
            return MatrixCursor(projection).apply {
                val columns = listOf(MediaStore.Images.Media.WIDTH, MediaStore.Images.Media.HEIGHT, MediaStore.Images.Media.ORIENTATION)
                addRow(projection!!.map { row[columns.indexOf(it)] })
            }
        }
        override fun query(uri: Uri, projection: Array<String>?, queryArgs: Bundle?, cancellationSignal: CancellationSignal?): MatrixCursor {
            if (uri == MediaStore.Images.Media.EXTERNAL_CONTENT_URI) {
                val cols = projection ?: arrayOf(MediaStore.Images.Media._ID)
                return MatrixCursor(cols).apply {
                    addRow(cols.map {
                        when (it) {
                            MediaStore.Images.Media._ID -> 1L
                            MediaStore.Images.Media.WIDTH -> row[0]
                            MediaStore.Images.Media.HEIGHT -> row[1]
                            MediaStore.Images.Media.ORIENTATION -> row[2]
                            MediaStore.Images.Media.DATE_TAKEN -> 1_700_000_000_000L
                            MediaStore.Images.Media.DATE_ADDED -> 1_700_000_000L
                            MediaStore.Images.Media.MIME_TYPE -> "image/jpeg"
                            MediaStore.Images.Media.DISPLAY_NAME -> "photo.jpg"
                            MediaStore.Images.Media.DATE_MODIFIED -> 1_700_000_000L
                            MediaStore.MediaColumns.IS_FAVORITE -> 0
                            MediaStore.MediaColumns.GENERATION_MODIFIED -> 1L
                            else -> null
                        }
                    }.toTypedArray())
                }
            }
            return query(uri, projection, null, null, null, cancellationSignal)
        }
        override fun openTypedAssetFile(uri: Uri, mimeTypeFilter: String, opts: Bundle?, signal: CancellationSignal?): android.content.res.AssetFileDescriptor? {
            thumbnailUris.add(uri)
            asked = opts?.getParcelable(ContentResolver.EXTRA_SIZE, Point::class.java)?.let { Size(it.x, it.y) }
            throw FileNotFoundException()
        }
        override fun getType(uri: Uri): String? = null
        override fun insert(uri: Uri, values: ContentValues?): Uri? = null
        override fun delete(uri: Uri, selection: String?, args: Array<String>?) = 0
        override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<String>?) = 0
    }

    private fun fetched(width: Int, height: Int, orientation: Int, box: Size, fit: String): Size? {
        Media.reset(width, height, orientation)
        Robolectric.setupContentProvider(Media::class.java, MediaStore.AUTHORITY)
        val module = PhotosModule(ExtensionContext(RuntimeEnvironment.getApplication(), "photos"))
        val done = CountDownLatch(1)
        module.picture("photos:content://media/external/images/media/5", box.width, box.height, fit, false, PictureCancellation()) { _, _ -> done.countDown() }
        done.await(5, TimeUnit.SECONDS)
        return Media.asked
    }

    /** A portrait stored on its side (4000 by 3000, turned 90) shows 3000 by 4000: a 1080 by 2400 box holds it at 0.36. */
    @Test fun aTurnedPhotoIsFetchedForItsUprightSides() {
        assertEquals(Size(1440, 1440), fetched(4000, 3000, 90, Size(1080, 2400), "contain"))
        assertEquals(Size(1440, 1440), fetched(4000, 3000, 270, Size(1080, 2400), "contain"))
        assertEquals(Size(2400, 2400), fetched(4000, 3000, 90, Size(1080, 2400), "cover"))
    }

    @Test fun anUnturnedPhotoIsFetchedForItsStoredSides() {
        assertEquals(Size(1080, 1080), fetched(4000, 3000, 0, Size(1080, 2400), "contain"))
        assertEquals(Size(3200, 3200), fetched(4000, 3000, 180, Size(1080, 2400), "cover"))
    }

    /** A hide while the ask sits behind earlier work on Photos's single-thread executor skips querying and loadThumbnail. */
    @Test fun aCancelledQueuedAskNeverTouchesMediaStore() {
        Media.reset(4000, 3000, 0)
        Robolectric.setupContentProvider(Media::class.java, MediaStore.AUTHORITY)
        val module = PhotosModule(ExtensionContext(RuntimeEnvironment.getApplication(), "photos"))
        val startedFirst = CountDownLatch(1)
        val releaseFirst = CountDownLatch(1)
        val workField = PhotosModule::class.java.getDeclaredField("work").apply { isAccessible = true }
        val executor = workField.get(module) as java.util.concurrent.ExecutorService
        executor.execute {
            startedFirst.countDown()
            releaseFirst.await(5, TimeUnit.SECONDS)
        }
        org.junit.Assert.assertTrue(startedFirst.await(5, TimeUnit.SECONDS))

        val cancelledSignal = PictureCancellation()
        var cancelledReplied = false
        module.picture("photos:content://media/external/images/media/9", 200, 200, "cover", false, cancelledSignal) { _, _ ->
            cancelledReplied = true
        }
        // Cancel while the ask is still queued behind the blocking task on Photos's executor.
        PictureCancels.retire(cancelledSignal)

        val sentinelUri = Uri.parse("content://media/external/images/media/10")
        val sentinel = CountDownLatch(1)
        module.picture("photos:$sentinelUri", 1080, 2400, "contain", false, PictureCancellation()) { _, _ ->
            sentinel.countDown()
        }
        releaseFirst.countDown()
        org.junit.Assert.assertTrue(sentinel.await(5, TimeUnit.SECONDS))
        org.junit.Assert.assertFalse("cancelled queued ask must not reply", cancelledReplied)
        assertEquals("only the live sentinel reached query", listOf(sentinelUri), Media.queriedUris.toList())
        assertEquals("only the live sentinel reached loadThumbnail", listOf(sentinelUri), Media.thumbnailUris.toList())
        assertEquals("sentinel fetched at its expected box size", Size(1080, 1080), Media.asked)
    }

    /** A provider-side OperationCanceledException (even if the provider cancels the query signal) while the host handle is live replies with a retryable cancellation. */
    @Test fun providerSideCancellationWithLiveSignalRepliesCancelled() {
        Media.reset(4000, 3000, 0)
        Media.throwCancelledOnQuery = true
        Media.cancelQuerySignalOnThrow = true
        Robolectric.setupContentProvider(Media::class.java, MediaStore.AUTHORITY)
        val module = PhotosModule(ExtensionContext(RuntimeEnvironment.getApplication(), "photos"))
        val signal = PictureCancellation()
        val replied = CountDownLatch(1)
        var outcome: String? = "unset"
        module.picture("photos:content://media/external/images/media/12", 200, 200, "cover", false, signal) { bitmap, error ->
            org.junit.Assert.assertNull(bitmap)
            outcome = error
            replied.countDown()
        }
        org.junit.Assert.assertTrue("live request must receive a reply", replied.await(5, TimeUnit.SECONDS))
        org.junit.Assert.assertFalse(signal.isCanceled)
        org.junit.Assert.assertNull("provider cancellation carries null error for retryable cancellation", outcome)
    }

    private fun moduleRequest(id: Int, body: String): IntArray {
        val bytes = body.toByteArray(Charsets.UTF_8)
        val n = (bytes.size + 3) / 4
        val words = IntArray(4 + n)
        words[0] = Requests.MODULE
        words[1] = id
        words[2] = 1 + n
        words[3] = bytes.size
        for (i in bytes.indices) words[4 + i / 4] = words[4 + i / 4] or ((bytes[i].toInt() and 0xff) shl ((i % 4) * 8))
        return words
    }

    /** Retiring a queued Photos ask through Owner stops it before MediaStore even while off-thread signal delivery is held. */
    @Test fun retiredAskThroughOwnerSkipsMediaStoreWhileSignalDeliveryIsHeld() {
        Media.reset(4000, 3000, 0)
        Host.pictureReplies.clear()
        Host.onPictureReply = null
        Robolectric.setupContentProvider(Media::class.java, MediaStore.AUTHORITY)
        val app = RuntimeEnvironment.getApplication()
        val photos = PhotosModule(ExtensionContext(app, "photos"))
        val cancelDeliveryStarted = CountDownLatch(1)
        val releaseCancelDelivery = CountDownLatch(1)
        val cancelDeliveryReturned = java.util.concurrent.atomic.AtomicBoolean(false)
        val blocker = object : ExactExtension(ExtensionContext(app, "blocker-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                cancel.onCancel {
                    cancelDeliveryStarted.countDown()
                    releaseCancelDelivery.await()
                    cancelDeliveryReturned.set(true)
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("blocker-photos", blocker)
        Extensions.installForTests("photos", photos)
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }
            .get(owner) as dev.exact.canvas.LooperThread
        val main = Owner::class.java.getDeclaredField("main").apply { isAccessible = true }
            .get(owner) as android.os.Handler
        Exact.owner = owner
        try {
            // 1. Occupy the single-thread cancellation delivery executor with another extension's listener.
            val blockerAsk = moduleRequest(201, """{"extension":"blocker-photos","picture":"blocker:1","width":40,"height":40,"fit":"cover","owned":false}""")
            owner.ask { owner.postRequests(blockerAsk, main) }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            owner.ask { owner.postRequests(intArrayOf(Requests.CANCEL_PICTURE, 202, 1, 201), main) }
            org.junit.Assert.assertTrue("blocker listener holds cancellation executor", cancelDeliveryStarted.await(5, TimeUnit.SECONDS))

            // 2. Hold Photos's worker executor while queueing the target ask, then retire it via Owner.
            val startedWork = CountDownLatch(1)
            val releaseWork = CountDownLatch(1)
            val workField = PhotosModule::class.java.getDeclaredField("work").apply { isAccessible = true }
            val executor = workField.get(photos) as java.util.concurrent.ExecutorService
            executor.execute {
                startedWork.countDown()
                releaseWork.await(5, TimeUnit.SECONDS)
            }
            org.junit.Assert.assertTrue(startedWork.await(5, TimeUnit.SECONDS))

            val retiredUri = Uri.parse("content://media/external/images/media/19")
            val retiredAsk = moduleRequest(203, """{"extension":"photos","picture":"photos:$retiredUri","width":200,"height":200,"fit":"cover","owned":false}""")
            owner.ask { owner.postRequests(retiredAsk, main) }
            shadowOf(android.os.Looper.getMainLooper()).idle()

            // Retire through Owner while the cancellation executor is still blocked on blocker's listener.
            owner.ask { owner.postRequests(intArrayOf(Requests.CANCEL_PICTURE, 204, 1, 203), main) }

            // 3. Queue a live sentinel behind the retired ask and release Photos's worker BEFORE unblocking signal delivery.
            val sentinelUri = Uri.parse("content://media/external/images/media/20")
            val sentinelReplied = CountDownLatch(1)
            Host.onPictureReply = { id, _ -> if (id == 205) sentinelReplied.countDown() }
            val sentinelAsk = moduleRequest(205, """{"extension":"photos","picture":"photos:$sentinelUri","width":1080,"height":2400,"fit":"contain","owned":false}""")
            owner.ask { owner.postRequests(sentinelAsk, main) }
            shadowOf(android.os.Looper.getMainLooper()).idle()

            releaseWork.countDown()
            org.junit.Assert.assertTrue("live sentinel completes while cancellation delivery is still held", sentinelReplied.await(5, TimeUnit.SECONDS))
            org.junit.Assert.assertFalse("held cancellation listener has not returned yet", cancelDeliveryReturned.get())
            assertEquals("only the live sentinel reached query", listOf(sentinelUri), Media.queriedUris.toList())
            assertEquals("only the live sentinel reached loadThumbnail", listOf(sentinelUri), Media.thumbnailUris.toList())
            assertEquals("retired ask produced no picture reply", listOf(205 to "NotFoundError"), Host.pictureReplies.toList())
        } finally {
            var drainError: Throwable? = null
            try {
                releaseCancelDelivery.countDown()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                Host.onPictureReply = null
                Host.pictureReplies.clear()
                Exact.owner = null
                Extensions.installForTests("blocker-photos", null)
                Extensions.installForTests("photos", null)
                Extensions.clearPictureStateForTests()
                thread.quitSafely(); thread.join(5000)
            }
            if (drainError != null) throw drainError
        }
    }

    /** Retiring an active Photos query cancels its platform signal immediately even while an unrelated extension's onCancel callback is blocked. */
    @Test fun activeProviderQueryCancelsEvenWhileUnrelatedListenerIsHeld() {
        Media.reset(4000, 3000, 0)
        Host.pictureReplies.clear()
        Host.onPictureReply = null
        Robolectric.setupContentProvider(Media::class.java, MediaStore.AUTHORITY)
        val app = RuntimeEnvironment.getApplication()
        val photos = PhotosModule(ExtensionContext(app, "photos"))
        val listenerHeld = CountDownLatch(1)
        val releaseListener = CountDownLatch(1)
        val listenerReturned = java.util.concurrent.atomic.AtomicBoolean(false)
        val blocker = object : ExactExtension(ExtensionContext(app, "blocker-active-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                cancel.onCancel {
                    listenerHeld.countDown()
                    releaseListener.await()
                    listenerReturned.set(true)
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("blocker-active-photos", blocker)
        Extensions.installForTests("photos", photos)
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }
            .get(owner) as dev.exact.canvas.LooperThread
        val main = Owner::class.java.getDeclaredField("main").apply { isAccessible = true }
            .get(owner) as android.os.Handler
        Exact.owner = owner
        try {
            // 1. Hold the extension-listener cancellation executor with an unrelated extension's callback.
            owner.ask {
                owner.postRequests(moduleRequest(211, """{"extension":"blocker-active-photos","picture":"blocker:active","width":40,"height":40,"fit":"cover","owned":false}"""), main)
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            owner.ask { owner.postRequests(intArrayOf(Requests.CANCEL_PICTURE, 212, 1, 211), main) }
            org.junit.Assert.assertTrue("unrelated extension listener holds listener executor", listenerHeld.await(5, TimeUnit.SECONDS))

            // 2. Start a Photos ask that enters and blocks inside ContentResolver.query.
            val activeUri = Uri.parse("content://media/external/images/media/21")
            val queryEntered = CountDownLatch(1)
            val providerCancelled = CountDownLatch(1)
            Media.blockUri = activeUri
            Media.queryEntered = queryEntered
            Media.providerCancelled = providerCancelled
            owner.ask {
                owner.postRequests(moduleRequest(213, """{"extension":"photos","picture":"photos:$activeUri","width":200,"height":200,"fit":"cover","owned":false}"""), main)
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertTrue("Photos entered ContentResolver.query", queryEntered.await(5, TimeUnit.SECONDS))

            // 3. Retire the active Photos ask while the unrelated extension listener is still held.
            owner.ask { owner.postRequests(intArrayOf(Requests.CANCEL_PICTURE, 214, 1, 213), main) }
            org.junit.Assert.assertTrue(
                "active provider query cancels on isolated platform executor while unrelated listener is still held",
                providerCancelled.await(5, TimeUnit.SECONDS),
            )
            org.junit.Assert.assertFalse("unrelated listener is still inside its callback", listenerReturned.get())
            assertEquals("unrelated listener latch is still held", 1L, releaseListener.count)

            // 4. A new visible photo completes immediately on Photos's freed executor while the listener is still held.
            val visibleUri = Uri.parse("content://media/external/images/media/22")
            val visibleReplied = CountDownLatch(1)
            Host.onPictureReply = { id, _ -> if (id == 215) visibleReplied.countDown() }
            owner.ask {
                owner.postRequests(moduleRequest(215, """{"extension":"photos","picture":"photos:$visibleUri","width":1080,"height":2400,"fit":"contain","owned":false}"""), main)
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertTrue("new visible photo completes without waiting for blocked listener", visibleReplied.await(5, TimeUnit.SECONDS))
            org.junit.Assert.assertFalse("unrelated listener remained inside callback through sentinel completion", listenerReturned.get())
            assertEquals("retired active photo never reached loadThumbnail", listOf(visibleUri), Media.thumbnailUris.toList())
            assertEquals("retired active photo produced no reply", listOf(215 to "NotFoundError"), Host.pictureReplies.toList())
        } finally {
            var drainError: Throwable? = null
            try {
                releaseListener.countDown()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                Host.onPictureReply = null
                Host.pictureReplies.clear()
                Exact.owner = null
                Extensions.installForTests("blocker-active-photos", null)
                Extensions.installForTests("photos", null)
                Extensions.clearPictureStateForTests()
                thread.quitSafely(); thread.join(5000)
            }
            if (drainError != null) throw drainError
        }
    }

    /** Coupled cancellation capacity guarantees an active query can still be interrupted when the rest of the pool is held,
     * keeps a waiting real Photos picture off Photos's serial worker so unrelated Photos calls proceed while all workers
     * are held, and drops the pending admission on retirement so it never enters MediaStore. */
    @Test fun independentProvidersUnderSameExtensionCancelConcurrentlyWithinPoolBound() {
        Media.reset(4000, 3000, 0)
        Host.pictureReplies.clear()
        Host.onPictureReply = null
        Robolectric.setupContentProvider(Media::class.java, MediaStore.AUTHORITY)
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).getInternalMutablePackageInfo(app.packageName).requestedPermissions =
            arrayOf(android.Manifest.permission.READ_MEDIA_IMAGES)
        shadowOf(app).grantPermissions(android.Manifest.permission.READ_MEDIA_IMAGES)
        val photos = PhotosModule(ExtensionContext(app, "shared-provider-ext"))
        val releaseHeldCancels = CountDownLatch(1)
        val heldCancelReturned = java.util.concurrent.atomic.AtomicInteger(0)
        val sevenHooksEntered = CountDownLatch(PictureCancels.MAX_PLATFORM_CANCEL_WORKERS - 1)
        var refusedExtraLease = false
        // One extension name serving both local providers with blocking inline cancellation hooks
        // and active Photos ContentResolver queries.
        val sharedExt = object : ExactExtension(ExtensionContext(app, "shared-provider-ext")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                if (source.startsWith("photos:local-")) {
                    val lease = cancel.acquireSignal()
                    if (lease == null) {
                        refusedExtraLease = true
                        return
                    }
                    lease.signal.setOnCancelListener {
                        sevenHooksEntered.countDown()
                        releaseHeldCancels.await()
                        heldCancelReturned.incrementAndGet()
                    }
                } else {
                    photos.picture(source, width, height, fit, owned, cancel, reply)
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("shared-provider-ext", sharedExt)
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }
            .get(owner) as dev.exact.canvas.LooperThread
        val main = Owner::class.java.getDeclaredField("main").apply { isAccessible = true }
            .get(owner) as android.os.Handler
        Exact.owner = owner
        try {
            // 1. Start an active Photos query (claims 1 of 8 coupled cancellation permits).
            val activeUri = Uri.parse("content://media/external/images/media/32")
            val activeQueryEntered = CountDownLatch(1)
            val activeProviderCancelled = CountDownLatch(1)
            Media.blockUri = activeUri
            Media.queryEntered = activeQueryEntered
            Media.providerCancelled = activeProviderCancelled
            owner.ask {
                owner.postRequests(moduleRequest(250, """{"extension":"shared-provider-ext","picture":"photos:$activeUri","width":200,"height":200,"fit":"cover","owned":false}"""), main)
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertTrue("active provider entered query", activeQueryEntered.await(5, TimeUnit.SECONDS))

            // 2. Claim the remaining 7 cancellation permits under the SAME extension name, and confirm an 8th cannot exceed capacity.
            val rest = PictureCancels.MAX_PLATFORM_CANCEL_WORKERS - 1
            for (k in 0 until rest) {
                owner.ask {
                    owner.postRequests(moduleRequest(220 + k, """{"extension":"shared-provider-ext","picture":"photos:local-$k","width":200,"height":200,"fit":"cover","owned":false}"""), main)
                }
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals("all 8 cancellation permits are now coupled to active operations", 0, PictureCancels.availablePermitsForTests())

            owner.ask {
                owner.postRequests(moduleRequest(240, """{"extension":"shared-provider-ext","picture":"photos:local-overflow","width":200,"height":200,"fit":"cover","owned":false}"""), main)
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertTrue("overflow request cannot take a 9th permit while all 8 are held", refusedExtraLease)

            // 3. Retire all 7 local providers first so 7 of 8 workers are held inside blocking hooks.
            val burstCancels = IntArray(rest * 4)
            for (k in 0 until rest) {
                burstCancels[k * 4] = Requests.CANCEL_PICTURE
                burstCancels[k * 4 + 1] = 260 + k
                burstCancels[k * 4 + 2] = 1
                burstCancels[k * 4 + 3] = 220 + k
            }
            owner.ask { owner.postRequests(burstCancels, main) }
            org.junit.Assert.assertTrue("all 7 other workers are now held in local hooks", sevenHooksEntered.await(5, TimeUnit.SECONDS))
            org.junit.Assert.assertTrue("pool stays within its 8-worker bound", PictureCancels.poolSizeForTests() <= PictureCancels.MAX_PLATFORM_CANCEL_WORKERS)

            // 4. Now retire the active Photos query: its reserved 8th permit guarantees immediate interruption while all 7 hooks stay held!
            owner.ask { owner.postRequests(intArrayOf(Requests.CANCEL_PICTURE, 290, 1, 250), main) }
            org.junit.Assert.assertTrue(
                "active query interrupts immediately on its reserved 8th worker while all 7 other workers stay held",
                activeProviderCancelled.await(5, TimeUnit.SECONDS),
            )
            assertEquals("none of the 7 held local hooks have returned yet", 0, heldCancelReturned.get())
            assertEquals("held local hook latch is still held", 1L, releaseHeldCancels.count)

            // 5. After Photos's cancellation worker finishes, its 1 permit returns (1 free), while the 7 held hooks keep occupying 7 slots.
            org.junit.Assert.assertTrue("Photos cancellation worker returned its permit", PictureCancels.awaitPermitForTests())
            val eighthEntered = CountDownLatch(1)
            // Occupy the 8th worker too so all 8 workers are held simultaneously.
            val eighthCancel = PictureCancellation()
            val eighthLease = eighthCancel.acquireSignal()!!
            eighthLease.signal.setOnCancelListener {
                eighthEntered.countDown()
                releaseHeldCancels.await()
            }
            PictureCancels.retire(eighthCancel)
            org.junit.Assert.assertTrue("all 8 workers are now held simultaneously", eighthEntered.await(5, TimeUnit.SECONDS))
            assertEquals(0, PictureCancels.availablePermitsForTests())

            // 6. Dispatch a real shown Photos picture through Owner while all 8 cancellation workers are held.
            //    It must wait outside Photos's serial worker so unrelated Photos calls (photoAssets) complete immediately.
            val waitingUri = Uri.parse("content://media/external/images/media/33")
            owner.ask {
                owner.postRequests(moduleRequest(251, """{"extension":"shared-provider-ext","picture":"photos:$waitingUri","width":200,"height":200,"fit":"cover","owned":false}"""), main)
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertTrue("Photos picture reached observable pending admission", PictureCancels.awaitWaitingCountForTests(1))
            org.junit.Assert.assertFalse("waiting picture has not entered MediaStore", waitingUri in Media.queriedUris)

            // Unrelated Photos call executes on Photos's serial worker immediately with all 8 hooks still held.
            val assetsDone = CountDownLatch(1)
            var assetsReply: org.json.JSONObject? = null
            photos.later("photoAssets", org.json.JSONObject().put("limit", 10), null, dev.exact.canvas.Cause("app")) {
                assetsReply = it
                assetsDone.countDown()
            }
            org.junit.Assert.assertTrue("photoAssets completes while all 8 cancellation hooks stay held", assetsDone.await(5, TimeUnit.SECONDS))
            assertEquals("photoAssets returned library page", 1, assetsReply!!.getJSONArray("assets").length())
            assertEquals("all 7 original held hooks are still held", 0, heldCancelReturned.get())
            assertEquals("held hook latch is still held", 1L, releaseHeldCancels.count)
            assertEquals("Photos picture is still waiting for capacity", 1, PictureCancels.waitingCountForTests())

            // Retire the waiting Photos picture through Owner: pending phase is removed immediately and never enters MediaStore.
            owner.ask { owner.postRequests(intArrayOf(Requests.CANCEL_PICTURE, 291, 1, 251), main) }
            org.junit.Assert.assertTrue("pending admission removed on retirement", PictureCancels.awaitWaitingCountForTests(0))

            // Release all 8 held hooks and confirm the retired waiting picture never touches MediaStore even after capacity returns.
            releaseHeldCancels.countDown()
            Extensions.flushPictureCancelsForTests()
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertFalse("retired waiting picture never entered MediaStore query", waitingUri in Media.queriedUris)
            org.junit.Assert.assertFalse("retired waiting picture never entered loadThumbnail", waitingUri in Media.thumbnailUris)

            // A fresh visible Photos picture succeeds once capacity has returned.
            val afterUri = Uri.parse("content://media/external/images/media/34")
            val afterReplied = CountDownLatch(1)
            Host.onPictureReply = { id, _ -> if (id == 252) afterReplied.countDown() }
            owner.ask {
                owner.postRequests(moduleRequest(252, """{"extension":"shared-provider-ext","picture":"photos:$afterUri","width":1080,"height":2400,"fit":"contain","owned":false}"""), main)
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertTrue("fresh visible photo completes once capacity returns", afterReplied.await(5, TimeUnit.SECONDS))
            org.junit.Assert.assertFalse("retired waiting picture still never entered MediaStore query", waitingUri in Media.queriedUris)
            assertEquals("only the live post-recovery photo reached loadThumbnail", listOf(afterUri), Media.thumbnailUris.toList())
        } finally {
            var drainError: Throwable? = null
            try {
                releaseHeldCancels.countDown()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                Host.onPictureReply = null
                Host.pictureReplies.clear()
                Exact.owner = null
                Extensions.installForTests("shared-provider-ext", null)
                Extensions.clearPictureStateForTests()
                thread.quitSafely(); thread.join(5000)
            }
            if (drainError != null) throw drainError
        }
    }

    /** A one-shot worker submission failure interrupts an active Photos query via off-UI retry even while main dispatch is held,
     * and also recovers cleanly when retry scheduling itself fails once. */
    @Test fun oneShotPlatformCancelSubmissionFailureStillInterruptsActivePhotosQuery() {
        Media.reset(4000, 3000, 0)
        Host.pictureReplies.clear()
        Host.onPictureReply = null
        Robolectric.setupContentProvider(Media::class.java, MediaStore.AUTHORITY)
        val app = RuntimeEnvironment.getApplication()
        val photos = PhotosModule(ExtensionContext(app, "photos"))
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("photos", photos)
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }
            .get(owner) as dev.exact.canvas.LooperThread
        val main = Owner::class.java.getDeclaredField("main").apply { isAccessible = true }
            .get(owner) as android.os.Handler
        val delivered = ArrayList<Int>()
        owner.asked = { words, _ ->
            delivered += words[1]
            Requests.detached(words, null)
        }
        Exact.owner = owner
        try {
            // Subcase A: one-shot worker submission failure while MAIN LOOPER IS HELD (never idled until after interruption!).
            val activeUri1 = Uri.parse("content://media/external/images/media/41")
            val queryEntered1 = CountDownLatch(1)
            val providerCancelled1 = CountDownLatch(1)
            Media.blockUri = activeUri1
            Media.queryEntered = queryEntered1
            Media.providerCancelled = providerCancelled1
            owner.ask {
                owner.postRequests(moduleRequest(410, """{"extension":"photos","picture":"photos:$activeUri1","width":200,"height":200,"fit":"cover","owned":false}"""), main)
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertTrue("Photos entered first query", queryEntered1.await(5, TimeUnit.SECONDS))

            val failedExec1 = java.util.concurrent.atomic.AtomicBoolean(false)
            PictureCancels.platformCancelExecutor = java.util.concurrent.Executor { task ->
                if (failedExec1.compareAndSet(false, true)) throw OutOfMemoryError("pthread_create failed")
                PictureCancels.delegatePlatformCancelForTests(task)
            }
            owner.ask { owner.postRequests(intArrayOf(Requests.CANCEL_PICTURE, 411, 1, 410), main) }
            // Do NOT run the main looper here: off-UI background retry scheduler must interrupt the query on its own!
            org.junit.Assert.assertTrue(
                "original signal interrupts active query via off-UI retry while main dispatch is held",
                providerCancelled1.await(5, TimeUnit.SECONDS),
            )
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertTrue("owner thread remains alive after submit failure", thread.isAlive)
            assertEquals("both batches delivered to main", listOf(410, 411), delivered)
            Extensions.flushPictureCancelsForTests()

            // Subcase B: BOTH worker submission AND background retry scheduling fail once WHILE MAIN DISPATCH IS HELD;
            // the pre-started resident off-main retry daemon delivers the original signal before main dispatch ever resumes!
            PictureCancels.resetExecutorsForTests()
            val activeUri2 = Uri.parse("content://media/external/images/media/42")
            val queryEntered2 = CountDownLatch(1)
            val providerCancelled2 = CountDownLatch(1)
            Media.blockUri = activeUri2
            Media.queryEntered = queryEntered2
            Media.providerCancelled = providerCancelled2
            owner.ask {
                owner.postRequests(moduleRequest(420, """{"extension":"photos","picture":"photos:$activeUri2","width":200,"height":200,"fit":"cover","owned":false}"""), main)
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertTrue("Photos entered second query", queryEntered2.await(5, TimeUnit.SECONDS))

            val failedExec2 = java.util.concurrent.atomic.AtomicBoolean(false)
            val failedRetry = java.util.concurrent.atomic.AtomicBoolean(false)
            PictureCancels.platformCancelExecutor = java.util.concurrent.Executor { task ->
                if (failedExec2.compareAndSet(false, true)) throw OutOfMemoryError("pthread_create failed")
                PictureCancels.delegatePlatformCancelForTests(task)
            }
            PictureCancels.retryScheduler = { _, _ ->
                if (failedRetry.compareAndSet(false, true)) throw java.util.concurrent.RejectedExecutionException("retry scheduler rejected")
                throw AssertionError("unexpected second schedule")
            }
            owner.ask { owner.postRequests(intArrayOf(Requests.CANCEL_PICTURE, 421, 1, 420), main) }
            org.junit.Assert.assertTrue("retry scheduler failure was exercised", failedRetry.get())
            assertEquals("main dispatch for CANCEL_PICTURE 421 is still held", listOf(410, 411, 420), delivered)
            // Do NOT run the main looper here: resident off-main retry daemon must interrupt the active query before main resumes!
            org.junit.Assert.assertTrue(
                "resident off-main retry daemon interrupts active query after both one-shot failures while main dispatch is held",
                providerCancelled2.await(5, TimeUnit.SECONDS),
            )
            assertEquals("original signal arrived before main dispatch resumed", listOf(410, 411, 420), delivered)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals("queued CANCEL_PICTURE 421 now delivered to main", listOf(410, 411, 420, 421), delivered)

            // Photos's serial executor is now free for a new visible photo.
            val visibleUri = Uri.parse("content://media/external/images/media/43")
            val visibleReplied = CountDownLatch(1)
            Host.onPictureReply = { id, _ -> if (id == 422) visibleReplied.countDown() }
            owner.ask {
                owner.postRequests(moduleRequest(422, """{"extension":"photos","picture":"photos:$visibleUri","width":1080,"height":2400,"fit":"contain","owned":false}"""), main)
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertTrue("new visible photo completes after recovered cancellation", visibleReplied.await(5, TimeUnit.SECONDS))
            assertEquals("retired active photos never reached loadThumbnail", listOf(visibleUri), Media.thumbnailUris.toList())
        } finally {
            var drainError: Throwable? = null
            try {
                PictureCancels.resetExecutorsForTests()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                Host.onPictureReply = null
                Host.pictureReplies.clear()
                Exact.owner = null
                Extensions.installForTests("photos", null)
                Extensions.clearPictureStateForTests()
                thread.quitSafely(); thread.join(5000)
            }
            if (drainError != null) throw drainError
        }
    }

    /** Eight Photos asks queued behind a blocked serial worker must not reserve process-wide cancellation permits:
     * an independent provider can start and cancel immediately while Photos's worker remains held, and retiring the
     * queued Photos asks prevents them from entering MediaStore once the worker unblocks. */
    @Test fun queuedPhotosBehindBlockedSerialWorkerDoNotReservePoolCapacity() {
        Media.reset(4000, 3000, 0)
        Host.pictureReplies.clear()
        Host.onPictureReply = null
        Robolectric.setupContentProvider(Media::class.java, MediaStore.AUTHORITY)
        val app = RuntimeEnvironment.getApplication()
        val photos = PhotosModule(ExtensionContext(app, "photos"))
        val indExec = java.util.concurrent.Executors.newSingleThreadExecutor()
        val indEntered = CountDownLatch(1)
        val indCancelled = CountDownLatch(1)
        val indDone = CountDownLatch(1)
        val independent = object : ExactExtension(ExtensionContext(app, "independent-photos")) {
            override fun later(name: String, args: org.json.JSONObject, reply: (org.json.JSONObject) -> Unit) = reply(org.json.JSONObject())
            override fun picture(source: String, width: Int, height: Int, fit: String, owned: Boolean,
                                 cancel: PictureCancellation, reply: (android.graphics.Bitmap?, String?) -> Unit) {
                cancel.whenSignal(indExec) { sig ->
                    sig.setOnCancelListener { indCancelled.countDown() }
                    indEntered.countDown()
                    if (sig.isCanceled) indCancelled.countDown()
                    indCancelled.await(5, TimeUnit.SECONDS)
                    indDone.countDown()
                }
            }
        }
        Extensions.clearPictureStateForTests()
        Extensions.installForTests("photos", photos)
        Extensions.installForTests("independent-photos", independent)
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }
            .get(owner) as dev.exact.canvas.LooperThread
        val main = Owner::class.java.getDeclaredField("main").apply { isAccessible = true }
            .get(owner) as android.os.Handler
        Exact.owner = owner
        val workStarted = CountDownLatch(1)
        val releaseWork = CountDownLatch(1)
        try {
            // 1. Block Photos's serial worker before any picture provider call enters (simulating a long copy/add).
            val workField = PhotosModule::class.java.getDeclaredField("work").apply { isAccessible = true }
            val executor = workField.get(photos) as java.util.concurrent.ExecutorService
            executor.execute {
                workStarted.countDown()
                releaseWork.await(5, TimeUnit.SECONDS)
            }
            org.junit.Assert.assertTrue("Photos serial worker is held", workStarted.await(5, TimeUnit.SECONDS))

            // 2. Dispatch 8 shown Photos pictures queued behind the blocked serial worker.
            for (k in 0 until PictureCancels.MAX_PLATFORM_CANCEL_WORKERS) {
                val uri = Uri.parse("content://media/external/images/media/${300 + k}")
                owner.ask {
                    owner.postRequests(moduleRequest(300 + k, """{"extension":"photos","picture":"photos:$uri","width":200,"height":200,"fit":"cover","owned":false}"""), main)
                }
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertTrue(PictureCancels.flushAdmissionsForTests())
            assertEquals("queued tasks behind a blocked serial worker reserve zero cancellation permits",
                PictureCancels.MAX_PLATFORM_CANCEL_WORKERS, PictureCancels.availablePermitsForTests())
            assertEquals("none are waiting on capacity", 0, PictureCancels.waitingCountForTests())

            // 3. An independent provider on another executor starts and cancels immediately while Photos's worker stays held.
            owner.ask {
                owner.postRequests(moduleRequest(320, """{"extension":"independent-photos","picture":"ind:1","width":200,"height":200,"fit":"cover","owned":false}"""), main)
            }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            org.junit.Assert.assertTrue("independent provider entered immediately while Photos worker stayed blocked",
                indEntered.await(5, TimeUnit.SECONDS))
            assertEquals("only the running independent provider holds a permit",
                PictureCancels.MAX_PLATFORM_CANCEL_WORKERS - 1, PictureCancels.availablePermitsForTests())

            owner.ask { owner.postRequests(intArrayOf(Requests.CANCEL_PICTURE, 321, 1, 320), main) }
            org.junit.Assert.assertTrue("independent provider cancelled immediately while Photos worker stayed blocked",
                indCancelled.await(5, TimeUnit.SECONDS))
            org.junit.Assert.assertTrue(indDone.await(5, TimeUnit.SECONDS))
            Extensions.flushPictureCancelsForTests()
            assertEquals("all 8 permits free again while Photos worker stays blocked",
                PictureCancels.MAX_PLATFORM_CANCEL_WORKERS, PictureCancels.availablePermitsForTests())
            assertEquals("Photos worker is still held", 1L, releaseWork.count)

            // 4. Retire all 8 queued Photos pictures, unblock Photos's worker, and verify none entered MediaStore.
            val cancels = IntArray(PictureCancels.MAX_PLATFORM_CANCEL_WORKERS * 4)
            for (k in 0 until PictureCancels.MAX_PLATFORM_CANCEL_WORKERS) {
                cancels[k * 4] = Requests.CANCEL_PICTURE
                cancels[k * 4 + 1] = 340 + k
                cancels[k * 4 + 2] = 1
                cancels[k * 4 + 3] = 300 + k
            }
            owner.ask { owner.postRequests(cancels, main) }
            releaseWork.countDown()
            executor.submit {}.get(5, TimeUnit.SECONDS)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            Extensions.flushPictureCancelsForTests()
            assertEquals("retired queued Photos asks never entered MediaStore", emptyList<Uri>(), Media.queriedUris.toList())
            assertEquals("all 8 permits remain free",
                PictureCancels.MAX_PLATFORM_CANCEL_WORKERS, PictureCancels.availablePermitsForTests())
        } finally {
            var drainError: Throwable? = null
            try {
                releaseWork.countDown()
                indCancelled.countDown()
                Extensions.clearPictureStateForTests()
                Extensions.flushPictureCancelsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                indExec.shutdownNow()
                Host.onPictureReply = null
                Host.pictureReplies.clear()
                Exact.owner = null
                Extensions.installForTests("photos", null)
                Extensions.installForTests("independent-photos", null)
                thread.quitSafely(); thread.join(5000)
            }
            if (drainError != null) throw drainError
        }
    }

    /** Per-executor admission submission runs off main and off the cancellation pool:
     * queueing two waiting requests on different executors while the pool is full (with 7 workers held in hooks)
     * and holding the first executor's submission must still allow the second waiting request on its independent
     * executor to dispatch, take the returned permit, and receive cancellation immediately, and submitting to a
     * blocking executor while capacity is free must never block Android main. */
    @Test fun blockingAdmissionExecutorSubmissionDoesNotOccupyCancellationWorkers() {
        val releaseHeldHooks = CountDownLatch(1)
        val sevenHooksEntered = CountDownLatch(PictureCancels.MAX_PLATFORM_CANCEL_WORKERS - 1)
        val submitEntered = CountDownLatch(1)
        val releaseSubmit = CountDownLatch(1)
        val blockingExecutor = java.util.concurrent.Executor { _ ->
            submitEntered.countDown()
            releaseSubmit.await(5, TimeUnit.SECONDS)
        }
        val mainSubmitEntered = CountDownLatch(1)
        val releaseMainSubmit = CountDownLatch(1)
        val blockingMainExecutor = java.util.concurrent.Executor { _ ->
            mainSubmitEntered.countDown()
            releaseMainSubmit.await(5, TimeUnit.SECONDS)
        }
        val indExec = java.util.concurrent.Executors.newSingleThreadExecutor()
        val indEntered = CountDownLatch(1)
        val indCancelled = CountDownLatch(1)
        val indDone = CountDownLatch(1)
        val mainBlockingCancel = PictureCancellation()
        val waitingCancel = PictureCancellation()
        val indCancel = PictureCancellation()
        try {
            // 0. Submitting to a blocking executor while capacity is free runs off main without stalling Android main.
            mainBlockingCancel.whenSignal(blockingMainExecutor) { _ -> }
            org.junit.Assert.assertTrue("blocking executor submission ran off main without blocking caller",
                mainSubmitEntered.await(5, TimeUnit.SECONDS))
            assertEquals("caller returned while blocking executor stayed held", 1L, releaseMainSubmit.count)
            PictureCancels.retire(mainBlockingCancel)
            releaseMainSubmit.countDown()

            // 1. Occupy 7 cancellation workers in held local provider hooks.
            for (k in 0 until PictureCancels.MAX_PLATFORM_CANCEL_WORKERS - 1) {
                val c = PictureCancellation()
                val lease = c.acquireSignal()!!
                lease.signal.setOnCancelListener {
                    sevenHooksEntered.countDown()
                    releaseHeldHooks.await()
                }
                PictureCancels.retire(c)
            }
            org.junit.Assert.assertTrue("7 cancellation workers held in local hooks",
                sevenHooksEntered.await(5, TimeUnit.SECONDS))

            // 2. Claim the 8th slot with a quick cancellation, and queue BOTH waiters (blockingExecutor first,
            //    independent executor second) BEFORE capacity returns.
            val eighthCancel = PictureCancellation()
            val eighthLease = eighthCancel.acquireSignal()!!
            val eighthGate = CountDownLatch(1)
            eighthLease.signal.setOnCancelListener { eighthGate.await(5, TimeUnit.SECONDS) }
            assertEquals(0, PictureCancels.availablePermitsForTests())

            waitingCancel.whenSignal(blockingExecutor) { _ -> }
            indCancel.whenSignal(indExec) { sig ->
                sig.setOnCancelListener { indCancelled.countDown() }
                indEntered.countDown()
                if (sig.isCanceled) indCancelled.countDown()
                indCancelled.await(5, TimeUnit.SECONDS)
                indDone.countDown()
            }
            org.junit.Assert.assertTrue("both waiters queued before 8th permit returns",
                PictureCancels.awaitWaitingCountForTests(2))

            PictureCancels.retire(eighthCancel)
            eighthGate.countDown()

            // 3. The blocking lane enters blockingExecutor.execute and blocks there, while the independent lane
            //    dispatches its already-waiting request onto indExec and enters its provider concurrently.
            org.junit.Assert.assertTrue("blocking lane entered blockingExecutor.execute",
                submitEntered.await(5, TimeUnit.SECONDS))
            org.junit.Assert.assertTrue("independent waiter dispatched and entered provider while blocking submission stayed held",
                indEntered.await(5, TimeUnit.SECONDS))
            assertEquals("blocking Executor.execute is still held", 1L, releaseSubmit.count)
            assertEquals("7 other hooks are still held", 1L, releaseHeldHooks.count)

            // 4. Retiring the independent provider cancels it immediately on the free 8th cancellation worker.
            PictureCancels.retire(indCancel)
            org.junit.Assert.assertTrue(
                "independent provider cancelled immediately while Executor.execute and 7 hooks stayed held",
                indCancelled.await(5, TimeUnit.SECONDS),
            )
            org.junit.Assert.assertTrue(indDone.await(5, TimeUnit.SECONDS))
            assertEquals("blocking Executor.execute remained held throughout cancellation", 1L, releaseSubmit.count)
        } finally {
            var drainError: Throwable? = null
            try {
                PictureCancels.retire(mainBlockingCancel)
                PictureCancels.retire(waitingCancel)
                PictureCancels.retire(indCancel)
                indCancelled.countDown()
                releaseMainSubmit.countDown()
                releaseSubmit.countDown()
                releaseHeldHooks.countDown()
                Extensions.flushPictureCancelsForTests()
                PictureCancels.flushAdmissionsForTests()
            } catch (e: Throwable) {
                drainError = e
            } finally {
                indExec.shutdownNow()
                Extensions.clearPictureStateForTests()
            }
            if (drainError != null) throw drainError
        }
    }
}
