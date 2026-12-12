package exact.photos

import android.Manifest
import android.content.ContentProvider
import android.content.ContentResolver
import android.content.ContentValues
import android.content.Intent
import android.database.Cursor
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Looper
import android.provider.MediaStore
import dev.exact.canvas.Cause
import dev.exact.canvas.ExtensionContext
import dev.exact.canvas.Native
import java.util.concurrent.ExecutorService
import org.json.JSONObject
import org.junit.Assert.assertEquals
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
import org.robolectric.util.ReflectionHelpers

/** MediaStore's list as a replacement reads it (LLP 1133.019.000 D1, D3): a failed query is a failure, never an empty
 * last page, and every resume under a grant announces the library's readers. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], manifest = Config.NONE, shadows = [LibraryTest.Host::class])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class LibraryTest {
    @Implements(Native::class, isInAndroidSdk = false)
    class Host {
        companion object {
            @JvmStatic @Implementation fun __staticInitializer__() {}
            @JvmStatic @Implementation fun underAgent(name: String) = isAgent
            @JvmStatic @Implementation fun appFile(path: String): String? =
                storageRoot?.let { java.io.File(it, path.removePrefix("app:/")).path }
            @JvmStatic @Implementation fun openApp(path: String): android.os.ParcelFileDescriptor? {
                val file = storageRoot?.let { java.io.File(it, path.removePrefix("app:/")) } ?: return null
                return if (file.isFile) android.os.ParcelFileDescriptor.open(file, android.os.ParcelFileDescriptor.MODE_READ_ONLY) else null
            }
            @JvmStatic @Implementation fun openAppWrite(path: String, mode: Int): android.os.ParcelFileDescriptor? {
                val file = storageRoot?.let { java.io.File(it, path.removePrefix("app:/")) } ?: return null
                file.parentFile?.mkdirs()
                return android.os.ParcelFileDescriptor.open(
                    file,
                    android.os.ParcelFileDescriptor.MODE_READ_WRITE or android.os.ParcelFileDescriptor.MODE_CREATE or android.os.ParcelFileDescriptor.MODE_TRUNCATE,
                )
            }
            @JvmStatic @Implementation fun now() = clockMs
            @JvmStatic @Implementation fun changed(topic: String) { announced += topic }
            @JvmStatic @Implementation fun pictureChanged(source: String, revoked: Boolean) { if (revoked) withdrawn += source }
            var isAgent = false
            var clockMs = 0.0
            var storageRoot: java.io.File? = null
            val announced = ArrayList<String>()
            val withdrawn = ArrayList<String>()
        }
    }

    /** A media provider that says its version, enforces MediaStore's per-API column schema, and projects each query. */
    class Media : ContentProvider() {
        companion object {
            private val baseColumns = setOf(
                MediaStore.Images.Media._ID,
                MediaStore.Images.Media.WIDTH,
                MediaStore.Images.Media.HEIGHT,
                MediaStore.Images.Media.ORIENTATION,
                MediaStore.Images.Media.DATE_TAKEN,
                MediaStore.Images.Media.DATE_ADDED,
                MediaStore.Images.Media.RELATIVE_PATH,
                MediaStore.Images.Media.BUCKET_DISPLAY_NAME,
                MediaStore.Images.Media.OWNER_PACKAGE_NAME,
                MediaStore.Images.Media.MIME_TYPE,
                MediaStore.Images.Media.DISPLAY_NAME,
                MediaStore.Images.Media.DATE_MODIFIED,
            )
            private val api30Columns = setOf(
                MediaStore.MediaColumns.IS_FAVORITE,
                MediaStore.MediaColumns.GENERATION_MODIFIED,
            )
            fun allowedColumns(): Set<String> = if (Build.VERSION.SDK_INT >= 30) baseColumns + api30Columns else baseColumns
            fun project(projection: Array<String>?, vararg rows: Map<String, Any?>): android.database.MatrixCursor {
                val cols = projection ?: allowedColumns().toTypedArray()
                return android.database.MatrixCursor(cols).apply {
                    for (row in rows) addRow(cols.map { row[it] }.toTypedArray())
                }
            }
            var answer: (Array<String>?) -> Cursor? = { null }
            var asked: Bundle? = null
            var lastProjection: Array<String>? = null
            var version = "1"
            var inserted: Pair<Uri, ContentValues>? = null
            var updatedPending: Int? = null
            var deletedUri: Uri? = null
            var writtenFile: java.io.File? = null
            var openHandler: ((Uri, String) -> android.os.ParcelFileDescriptor?)? = null
        }
        private fun validate(projection: Array<String>?) {
            lastProjection = projection
            if (projection == null) return
            val allowed = allowedColumns()
            val bad = projection.firstOrNull { it !in allowed }
            if (bad != null) throw IllegalArgumentException("Invalid column $bad")
        }
        override fun onCreate() = true
        override fun call(method: String, arg: String?, extras: Bundle?) = Bundle().apply { putString(Intent.EXTRA_TEXT, version) }
        override fun query(uri: Uri, projection: Array<String>?, args: Bundle?, signal: CancellationSignal?): Cursor? {
            asked = args
            validate(projection)
            return answer(projection)
        }
        override fun query(uri: Uri, projection: Array<String>?, selection: String?, args: Array<String>?, order: String?): Cursor? {
            validate(projection)
            return answer(projection)
        }
        override fun getType(uri: Uri): String? = null
        override fun insert(uri: Uri, values: ContentValues?): Uri? {
            inserted = uri to ContentValues(values)
            return Uri.withAppendedPath(uri, "42")
        }
        override fun openFile(uri: Uri, mode: String): android.os.ParcelFileDescriptor? {
            openHandler?.let { return it(uri, mode) }
            val file = writtenFile ?: return null
            return android.os.ParcelFileDescriptor.open(file, android.os.ParcelFileDescriptor.MODE_READ_WRITE or android.os.ParcelFileDescriptor.MODE_CREATE or android.os.ParcelFileDescriptor.MODE_TRUNCATE)
        }
        override fun delete(uri: Uri, selection: String?, args: Array<String>?): Int {
            deletedUri = uri
            return 1
        }
        override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<String>?): Int {
            updatedPending = values?.getAsInteger(MediaStore.MediaColumns.IS_PENDING)
            return 1
        }
    }

    private lateinit var module: PhotosModule

    @Before fun granted() {
        val app = RuntimeEnvironment.getApplication()
        Robolectric.setupContentProvider(Media::class.java, MediaStore.AUTHORITY)
        shadowOf(app.packageManager).getInternalMutablePackageInfo(app.packageName).requestedPermissions =
            arrayOf(Manifest.permission.READ_MEDIA_IMAGES)
        shadowOf(app).grantPermissions(Manifest.permission.READ_MEDIA_IMAGES)
        Host.isAgent = false
        Host.clockMs = 0.0
        Host.storageRoot = java.io.File(app.cacheDir, "photos-test").apply { mkdirs() }
        PhotosModule.videoProbe = { false }
        module = PhotosModule(ExtensionContext(app, "photos"))
        Host.announced.clear()
        Host.withdrawn.clear()
        Media.lastProjection = null
        Media.version = "1"
        Media.inserted = null
        Media.updatedPending = null
        Media.deletedUri = null
        Media.writtenFile = null
        Media.openHandler = null
    }

    private fun assets(args: JSONObject = JSONObject()): JSONObject {
        var answer: JSONObject? = null
        module.later("photoAssets", args.put("limit", 10), null, Cause("app")) { answer = it }
        ReflectionHelpers.getField<ExecutorService>(module, "work").submit {}.get()
        shadowOf(Looper.getMainLooper()).idle()
        return answer!!
    }

    @Test fun noCursorIsAnUnknownError() {
        Media.answer = { null }
        assertEquals("UnknownError", assets().optString("error"))
    }

    @Test fun aProvidersFailureIsAnUnknownError() {
        Media.answer = { throw IllegalStateException("the volume went away") }
        assertEquals("UnknownError", assets().optString("error"))
    }

    @Test fun aHatchsFailureIsAnUnknownError() {
        Media.answer = { proj -> Media.project(proj) }
        PhotosModule.queryArgsHatch = { throw IllegalStateException("the app's own lookup failed") }
        try { assertEquals("UnknownError", assets().optString("error")) } finally { PhotosModule.queryArgsHatch = null }
    }

    /** Under a selection, a resume withdraws a picture whose photo has no row, though nothing read the status first,
     * and keeps one whose check answered no cursor. */
    @Test fun aLimitedResumeWithdrawsOnlyWhatHasNoRow() {
        val app = RuntimeEnvironment.getApplication()
        val selected = "android.permission.READ_MEDIA_VISUAL_USER_SELECTED"
        shadowOf(app.packageManager).getInternalMutablePackageInfo(app.packageName).requestedPermissions =
            arrayOf(Manifest.permission.READ_MEDIA_IMAGES, selected)
        shadowOf(app).denyPermissions(Manifest.permission.READ_MEDIA_IMAGES)
        shadowOf(app).grantPermissions(selected)
        val drawn = ReflectionHelpers.getField<LinkedHashSet<String>>(module, "drawn")
        drawn.add("content://media/external/images/media/5")
        Media.answer = { proj -> Media.project(proj) }
        module.resumed()
        ReflectionHelpers.getField<ExecutorService>(module, "work").submit {}.get()
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf("photos:content://media/external/images/media/5"), Host.withdrawn)

        drawn.add("content://media/external/images/media/6")
        Media.answer = { null }
        module.resumed()
        ReflectionHelpers.getField<ExecutorService>(module, "work").submit {}.get()
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(1, Host.withdrawn.size)
    }

    @Test fun aRefusedQueryIsANotAllowedErrorWithNoProviderMessage() {
        Media.answer = { throw SecurityException("content://media/external/images/media/5 is not yours") }
        val answer = assets()
        assertEquals("NotAllowedError", answer.optString("error"))
        assertEquals("", answer.optString("message"))
    }

    @Test fun aCancelledQueryIsAnAbortError() {
        Media.answer = { throw android.os.OperationCanceledException() }
        assertEquals("AbortError", assets().optString("error"))
    }

    @Test fun aResumeWithTheSameStatusAnnouncesTheLibrary() {
        Media.answer = { proj -> Media.project(proj) }
        assertEquals(0, assets().getJSONArray("assets").length())
        Host.announced.clear()
        module.resumed()
        assertEquals(listOf("photos.photoAssets", "photos.photoChanges"), Host.announced)
    }

    /** The screenshot filter and a page's key join the `queryArgs` hatch's selection, whose arguments keep their
     * places (LLP 1133.019 D9, 1133.019.000 D4). */
    @Test fun theFilterJoinsTheHatchsSelection() {
        Media.answer = { proj -> Media.project(proj) }
        PhotosModule.queryArgsHatch = {
            it.putString(ContentResolver.QUERY_ARG_SQL_SELECTION, "${MediaStore.Images.Media.MIME_TYPE} = ?")
            it.putStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS, arrayOf("image/png"))
        }
        try {
            val cursor = android.util.Base64.encodeToString("mediastore\n100\n\n7".toByteArray(), android.util.Base64.NO_WRAP)
            assets(JSONObject().put("subtypes", org.json.JSONArray().put("screenshot")).put("cursor", cursor))
        } finally { PhotosModule.queryArgsHatch = null }
        val asked = Media.asked!!
        val path = "rtrim(relative_path, '/')"
        assertEquals("(mime_type = ?) AND ($path LIKE 'Screenshots' OR $path LIKE '%/Screenshots') AND " +
            "((datetaken < 100 OR datetaken IS NULL OR (datetaken = 100 AND (date_added IS NULL AND _id < 7))))",
            asked.getString(ContentResolver.QUERY_ARG_SQL_SELECTION))
        assertEquals(listOf("image/png"), asked.getStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS)!!.toList())
    }

    /** While the read is `prompt`, a resume with the same status announces nothing, so nothing asks again. */
    @Test fun aResumeWithoutAGrantAnnouncesNothing() {
        shadowOf(RuntimeEnvironment.getApplication()).denyPermissions(Manifest.permission.READ_MEDIA_IMAGES)
        module.later("photoLibraryStatus", JSONObject()) {}
        module.resumed()
        assertEquals(emptyList<String>(), Host.announced)
    }

    /** A status that changed but not in its read (here MediaStore's version) announces the status alone. */
    @Test fun aResumeWithAnotherVersionButNoGrantAnnouncesTheStatusAlone() {
        shadowOf(RuntimeEnvironment.getApplication()).denyPermissions(Manifest.permission.READ_MEDIA_IMAGES)
        module.later("photoLibraryStatus", JSONObject()) {}
        Media.version = "2"
        module.resumed()
        assertEquals(listOf("photos.photoLibraryStatus"), Host.announced)
    }

    /** #2463: addToPhotoLibrary writes a verified movie to MediaStore.Video and answers { asset: null }
     * without announcing image-only listings; audio-only or non-movie extensions fail DataError before insert. */
    @Test fun addMovieWritesToMediaStoreVideoAndRejectsInvalidFiles() {
        val app = RuntimeEnvironment.getApplication()
        val ctx = ExtensionContext(app, "photos")
        val movieFile = ctx.file("app:/tmp/clip.mp4")!!
        movieFile.parentFile?.mkdirs()
        movieFile.writeBytes(byteArrayOf(0, 0, 0, 24, 102, 116, 121, 112))
        val outFile = java.io.File.createTempFile("mediastore-video-", ".mp4")
        outFile.deleteOnExit()
        Media.writtenFile = outFile

        // Valid movie extension + video track -> inserts into MediaStore.Video, clears IS_PENDING, returns asset: null.
        var probed = false
        PhotosModule.videoProbe = { probed = true; true }
        var reply: JSONObject? = null
        module.later("addToPhotoLibrary", JSONObject().put("path", "app:/tmp/clip.mp4"), null, Cause("app")) { reply = it }
        ReflectionHelpers.getField<ExecutorService>(module, "work").submit {}.get()
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(true, probed)
        assertEquals(true, reply!!.isNull("asset"))
        assertEquals("", reply!!.optString("error"))
        assertEquals(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, Media.inserted?.first)
        assertEquals("video/mp4", Media.inserted?.second?.getAsString(MediaStore.MediaColumns.MIME_TYPE))
        assertEquals(1, Media.inserted?.second?.getAsInteger(MediaStore.MediaColumns.IS_PENDING))
        assertEquals(0, Media.updatedPending)
        assertEquals(8, outFile.readBytes().size)
        assertEquals(emptyList<String>(), Host.announced)

        // Audio-only .mp4 (no video track) -> DataError before touching MediaStore.
        Media.inserted = null
        PhotosModule.videoProbe = { false }
        reply = null
        module.later("addToPhotoLibrary", JSONObject().put("path", "app:/tmp/clip.mp4"), null, Cause("app")) { reply = it }
        ReflectionHelpers.getField<ExecutorService>(module, "work").submit {}.get()
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("DataError", reply!!.optString("error"))
        assertEquals(null, Media.inserted)

        // Non-movie extension (.bin) even if videoProbe would pass -> DataError before touching MediaStore.
        val binFile = ctx.file("app:/tmp/clip.bin")!!
        binFile.writeBytes(byteArrayOf(0, 0, 0, 24, 102, 116, 121, 112))
        PhotosModule.videoProbe = { true }
        reply = null
        module.later("addToPhotoLibrary", JSONObject().put("path", "app:/tmp/clip.bin"), null, Cause("app")) { reply = it }
        ReflectionHelpers.getField<ExecutorService>(module, "work").submit {}.get()
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("DataError", reply!!.optString("error"))
        assertEquals(null, Media.inserted)

        // Defensive check: copyPhotoAsset refuses a MediaStore.Video URI.
        reply = null
        module.later("copyPhotoAsset", JSONObject().put("asset", "content://media/external/video/media/42"), null, Cause("app")) { reply = it }
        val work = ReflectionHelpers.getField<ExecutorService>(module, "work")
        work.submit {}.get()
        shadowOf(Looper.getMainLooper()).idle()
        work.submit {}.get()
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("NotFoundError", reply!!.optString("error"))
    }

    /** #2463: under the agent, a verified movie answers { asset: null } without joining the image-only library. */
    @Test fun agentAddMovieAnswersNullAssetAndRejectsAudioOnly() {
        val app = RuntimeEnvironment.getApplication()
        Host.isAgent = true
        val agentModule = PhotosModule(ExtensionContext(app, "photos"))
        val ctx = ExtensionContext(app, "photos")
        val movieFile = ctx.file("app:/tmp/agent-clip.mov")!!
        movieFile.parentFile?.mkdirs()
        movieFile.writeBytes(byteArrayOf(0, 0, 0, 20, 102, 116, 121, 112))

        PhotosModule.videoProbe = { true }
        var reply: JSONObject? = null
        agentModule.later("addToPhotoLibrary", JSONObject().put("path", "app:/tmp/agent-clip.mov"), null, Cause("app")) { reply = it }
        ReflectionHelpers.getField<ExecutorService>(agentModule, "work").submit {}.get()
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(true, reply!!.isNull("asset"))
        assertEquals("", reply!!.optString("error"))
        assertEquals(emptyList<String>(), Host.announced)

        PhotosModule.videoProbe = { false }
        reply = null
        agentModule.later("addToPhotoLibrary", JSONObject().put("path", "app:/tmp/agent-clip.mov"), null, Cause("app")) { reply = it }
        ReflectionHelpers.getField<ExecutorService>(agentModule, "work").submit {}.get()
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("DataError", reply!!.optString("error"))
    }

    private fun tinyPngBytes(): ByteArray = android.util.Base64.decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+X2dIAAAAASUVORK5CYII=",
        android.util.Base64.DEFAULT,
    )

    private fun tinyPngBytes2(): ByteArray = android.util.Base64.decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGP4z8DAwPAfAAcAAf9+CLHQAAAAAElFTkSuQmCC",
        android.util.Base64.DEFAULT,
    )

    /** #3030: MediaStore has no content-only version (DATE_MODIFIED is 1 s file mtime; GENERATION_MODIFIED moves on
     * metadata updates such as IS_FAVORITE), so `contentVersion` is omitted by rule while `android.dateModified` and
     * `android.generationModified` expose MediaStore's own columns honestly. */
    @Test fun androidOmitsContentVersionAndExposesMediaStoreModificationFields() {
        fun row(dateModifiedSec: Long?, favorite: Int, generation: Long?): Map<String, Any?> = mapOf(
            MediaStore.Images.Media._ID to 7L,
            MediaStore.Images.Media.WIDTH to 480,
            MediaStore.Images.Media.HEIGHT to 360,
            MediaStore.Images.Media.ORIENTATION to 0,
            MediaStore.Images.Media.DATE_TAKEN to 1781197620000L,
            MediaStore.Images.Media.DATE_ADDED to 1781197620L,
            MediaStore.Images.Media.RELATIVE_PATH to "Pictures/Screenshots/",
            MediaStore.Images.Media.BUCKET_DISPLAY_NAME to "Screenshots",
            MediaStore.Images.Media.OWNER_PACKAGE_NAME to "com.android.systemui",
            MediaStore.Images.Media.MIME_TYPE to "image/png",
            MediaStore.Images.Media.DISPLAY_NAME to "shot.png",
            MediaStore.Images.Media.DATE_MODIFIED to dateModifiedSec,
            MediaStore.MediaColumns.IS_FAVORITE to favorite,
            MediaStore.MediaColumns.GENERATION_MODIFIED to generation,
        )

        // Initial screenshot: contentVersion omitted by rule; android.dateModified and generationModified populated.
        Media.answer = { proj -> Media.project(proj, row(1781197620L, 0, 10L)) }
        val initial = assets().getJSONArray("assets").getJSONObject(0)
        assertEquals(false, initial.getBoolean("favorite"))
        assertEquals(true, initial.isNull("contentVersion"))
        assertEquals(1781197620000.0, initial.getJSONObject("android").getDouble("dateModified"), 0.0)
        assertEquals(10L, initial.getJSONObject("android").getLong("generationModified"))

        // Favorite tap: IS_FAVORITE and GENERATION_MODIFIED move while DATE_MODIFIED stays unchanged.
        Media.answer = { proj -> Media.project(proj, row(1781197620L, 1, 11L)) }
        val favorited = assets().getJSONArray("assets").getJSONObject(0)
        assertEquals(true, favorited.getBoolean("favorite"))
        assertEquals(true, favorited.isNull("contentVersion"))
        assertEquals(1781197620000.0, favorited.getJSONObject("android").getDouble("dateModified"), 0.0)
        assertEquals(11L, favorited.getJSONObject("android").getLong("generationModified"))

        // File edit advancing DATE_MODIFIED: android.dateModified advances; contentVersion stays null by rule.
        Media.answer = { proj -> Media.project(proj, row(1781197635L, 1, 12L)) }
        val laterEdit = assets().getJSONArray("assets").getJSONObject(0)
        assertEquals(true, laterEdit.isNull("contentVersion"))
        assertEquals(1781197635000.0, laterEdit.getJSONObject("android").getDouble("dateModified"), 0.0)
        assertEquals(12L, laterEdit.getJSONObject("android").getLong("generationModified"))

        // Missing or non-positive DATE_MODIFIED -> android.dateModified omitted by rule.
        for (missing in listOf<Long?>(null, 0L, -1L)) {
            Media.answer = { proj -> Media.project(proj, row(missing, 0, 14L)) }
            val unknown = assets().getJSONArray("assets").getJSONObject(0)
            assertEquals(true, unknown.isNull("contentVersion"))
            assertEquals(true, unknown.getJSONObject("android").isNull("dateModified"))
            assertEquals(14L, unknown.getJSONObject("android").getLong("generationModified"))
        }

        // Agent substitute on API 34: fixtures start at generation 1; adding after a 250 ms clock advance assigns a
        // newer generation and truncates dateModified to whole seconds (matching MediaStore's 1 s precision).
        val app = RuntimeEnvironment.getApplication()
        Host.isAgent = true
        val ctx = ExtensionContext(app, "photos")
        val agentModule = PhotosModule(ctx)
        val agentLib = ReflectionHelpers.callInstanceMethod<AgentLibrary>(agentModule, "getLibrary")
        agentLib.access = "full"
        agentLib.assets.add(AgentLibrary.Asset("agent-1", byteArrayOf(1, 2, 3), 10, 10, 1781197620000.0, false, "image/jpeg", "agent-1.jpg"))
        var agentReply: JSONObject? = null
        agentModule.later("photoAssets", JSONObject().put("limit", 10), null, Cause("app")) { agentReply = it }
        val agentRow = agentReply!!.getJSONArray("assets").getJSONObject(0)
        assertEquals(true, agentRow.isNull("contentVersion"))
        assertEquals(1781197620000.0, agentRow.getJSONObject("android").getDouble("dateModified"), 0.0)
        val initialGen = agentRow.getJSONObject("android").getLong("generationModified")
        assertEquals(1L, initialGen)

        val addFile = ctx.file("app:/tmp/add-3030.png")!!
        addFile.parentFile?.mkdirs()
        addFile.writeBytes(tinyPngBytes())
        Host.clockMs = 250.0
        var addReply: JSONObject? = null
        agentModule.later("addToPhotoLibrary", JSONObject().put("path", "app:/tmp/add-3030.png"), null, Cause("app")) { addReply = it }
        assertEquals("", addReply!!.optString("error"))
        val addedId = addReply.getString("asset")
        agentReply = null
        agentModule.later("photoAssets", JSONObject().put("limit", 10), null, Cause("app")) { agentReply = it }
        val addedRow = agentReply!!.getJSONArray("assets").getJSONObject(0)
        assertEquals(addedId, addedRow.getString("id"))
        assertEquals(true, addedRow.isNull("contentVersion"))
        assertEquals(1781197620000.0 + 86_400_000.0 + 250.0, addedRow.getDouble("creationDate"), 0.0)
        assertEquals(1781197620000.0 + 86_400_000.0, addedRow.getJSONObject("android").getDouble("dateModified"), 0.0)
        assertEquals(initialGen + 1L, addedRow.getJSONObject("android").getLong("generationModified"))
    }

    /** #3030: API 29 lacks `IS_FAVORITE` and `GENERATION_MODIFIED`, so `columns` must omit them (enforced by [Media]'s
     * schema check), `android.generationModified` is null in both MediaStore and the agent substitute, and
     * `contentVersion` stays null by rule. */
    @Test
    @Config(sdk = [29])
    fun api29OmitsGenerationModifiedInMediaStoreAndAgentSubstitute() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).getInternalMutablePackageInfo(app.packageName).requestedPermissions =
            arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE)
        shadowOf(app).grantPermissions(Manifest.permission.READ_EXTERNAL_STORAGE)
        val row29: Map<String, Any?> = mapOf(
            MediaStore.Images.Media._ID to 9L,
            MediaStore.Images.Media.WIDTH to 480,
            MediaStore.Images.Media.HEIGHT to 360,
            MediaStore.Images.Media.ORIENTATION to 0,
            MediaStore.Images.Media.DATE_TAKEN to 1781197620000L,
            MediaStore.Images.Media.DATE_ADDED to 1781197620L,
            MediaStore.Images.Media.RELATIVE_PATH to "Pictures/",
            MediaStore.Images.Media.BUCKET_DISPLAY_NAME to "Pictures",
            MediaStore.Images.Media.OWNER_PACKAGE_NAME to null,
            MediaStore.Images.Media.MIME_TYPE to "image/jpeg",
            MediaStore.Images.Media.DISPLAY_NAME to "img.jpg",
            MediaStore.Images.Media.DATE_MODIFIED to 1781197625L,
        )
        Media.answer = { proj -> Media.project(proj, row29) }
        val row = assets().getJSONArray("assets").getJSONObject(0)
        assertEquals(true, row.isNull("contentVersion"))
        assertEquals(1781197625000.0, row.getJSONObject("android").getDouble("dateModified"), 0.0)
        assertEquals(true, row.getJSONObject("android").isNull("generationModified"))
        // Verify the fake provider rejects API 30+ columns on API 29 as real MediaStore does.
        var rejected = false
        try {
            app.contentResolver.query(
                MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                arrayOf(MediaStore.Images.Media._ID, MediaStore.MediaColumns.GENERATION_MODIFIED),
                null, null, null,
            )
        } catch (_: IllegalArgumentException) {
            rejected = true
        }
        assertEquals(true, rejected)

        // Agent substitute on API 29 applies the same availability and whole-second truncation rules.
        Host.isAgent = true
        val ctx = ExtensionContext(app, "photos")
        val agentModule = PhotosModule(ctx)
        val agentLib = ReflectionHelpers.callInstanceMethod<AgentLibrary>(agentModule, "getLibrary")
        agentLib.access = "full"
        agentLib.assets.add(AgentLibrary.Asset("agent-1", byteArrayOf(1, 2, 3), 10, 10, 1781197625000.0, false, "image/jpeg", "agent-1.jpg"))
        val addFile = ctx.file("app:/tmp/add-29.png")!!
        addFile.parentFile?.mkdirs()
        addFile.writeBytes(tinyPngBytes())
        Host.clockMs = 250.0
        var addReply: JSONObject? = null
        agentModule.later("addToPhotoLibrary", JSONObject().put("path", "app:/tmp/add-29.png"), null, Cause("app")) { addReply = it }
        assertEquals("", addReply!!.optString("error"))
        var agentReply: JSONObject? = null
        agentModule.later("photoAssets", JSONObject().put("limit", 10), null, Cause("app")) { agentReply = it }
        val agentRow = agentReply!!.getJSONArray("assets").getJSONObject(0)
        assertEquals(true, agentRow.isNull("contentVersion"))
        assertEquals(1781197625000.0 + 86_400_000.0, agentRow.getJSONObject("android").getDouble("dateModified"), 0.0)
        assertEquals(true, agentRow.getJSONObject("android").isNull("generationModified"))
    }

    /** #3030: two agent sessions sharing app:/tmp import different images under the same generated name; neither
     * session reports a `contentVersion` for the app-writable import. */
    @Test fun twoAgentSessionsSharingTmpOmitContentVersionForImports() {
        val app = RuntimeEnvironment.getApplication()
        Host.isAgent = true
        val ctx = ExtensionContext(app, "photos")
        val bytes1 = tinyPngBytes()
        val bytes2 = tinyPngBytes2()
        assertEquals(false, bytes1.contentEquals(bytes2))
        val in1 = ctx.file("app:/tmp/shared-in-1.png")!!.apply { parentFile?.mkdirs(); writeBytes(bytes1) }
        val in2 = ctx.file("app:/tmp/shared-in-2.png")!!.apply { parentFile?.mkdirs(); writeBytes(bytes2) }
        assertEquals(true, in1.isFile && in2.isFile)

        fun makeSession(): PhotosModule {
            val mod = PhotosModule(ExtensionContext(app, "photos"))
            val lib = ReflectionHelpers.callInstanceMethod<AgentLibrary>(mod, "getLibrary")
            lib.access = "full"
            lib.assets.add(AgentLibrary.Asset("agent-1", byteArrayOf(1, 2, 3), 10, 10, 1781197620000.0, false, "image/jpeg", "agent-1.jpg"))
            return mod
        }
        fun call(mod: PhotosModule, name: String, args: JSONObject): JSONObject {
            var out: JSONObject? = null
            mod.later(name, args, null, Cause("app")) { out = it }
            return out!!
        }

        val session1 = makeSession()
        val session2 = makeSession()
        val tok1 = call(session1, "photoChanges", JSONObject()).getString("token")
        val tok2 = call(session2, "photoChanges", JSONObject()).getString("token")

        val id1 = call(session1, "addToPhotoLibrary", JSONObject().put("path", "app:/tmp/shared-in-1.png")).getString("asset")
        val id2 = call(session2, "addToPhotoLibrary", JSONObject().put("path", "app:/tmp/shared-in-2.png")).getString("asset")
        assertEquals("agent-2", id1)
        assertEquals("agent-2", id2)
        val sharedBacking = ctx.file("app:/tmp/photos-library/agent-2.png")!!
        assertEquals(true, sharedBacking.readBytes().contentEquals(bytes2))

        for ((session, tok) in listOf(session1 to tok1, session2 to tok2)) {
            val listRow = call(session, "photoAssets", JSONObject().put("limit", 10)).getJSONArray("assets").getJSONObject(0)
            assertEquals("agent-2", listRow.getString("id"))
            assertEquals(true, listRow.isNull("contentVersion"))
            val changeRow = call(session, "photoChanges", JSONObject().put("since", tok)).getJSONArray("added").getJSONObject(0)
            assertEquals("agent-2", changeRow.getString("id"))
            assertEquals(true, changeRow.isNull("contentVersion"))
        }
    }

    private fun writeExifJpeg(
        file: java.io.File,
        latDms: String? = null,
        latRef: String? = null,
        lonDms: String? = null,
        lonRef: String? = null,
        alt: String? = null,
        altRef: String? = null,
    ): java.io.File {
        file.parentFile?.mkdirs()
        val bmp = android.graphics.Bitmap.createBitmap(4, 4, android.graphics.Bitmap.Config.ARGB_8888)
        java.io.FileOutputStream(file).use { out ->
            bmp.compress(android.graphics.Bitmap.CompressFormat.JPEG, 90, out)
        }
        if (latDms != null || lonDms != null || alt != null) {
            val exif = android.media.ExifInterface(file.path)
            if (latDms != null) exif.setAttribute(android.media.ExifInterface.TAG_GPS_LATITUDE, latDms)
            if (latRef != null) exif.setAttribute(android.media.ExifInterface.TAG_GPS_LATITUDE_REF, latRef)
            if (lonDms != null) exif.setAttribute(android.media.ExifInterface.TAG_GPS_LONGITUDE, lonDms)
            if (lonRef != null) exif.setAttribute(android.media.ExifInterface.TAG_GPS_LONGITUDE_REF, lonRef)
            if (alt != null) exif.setAttribute(android.media.ExifInterface.TAG_GPS_ALTITUDE, alt)
            if (altRef != null) exif.setAttribute(android.media.ExifInterface.TAG_GPS_ALTITUDE_REF, altRef)
            exif.saveAttributes()
        }
        return file
    }

    /** #3689: ExifLocation parses double-precision DMS coordinates, optional signed altitude, and rejects bad values. */
    @Test fun exifLocationParsesDoublePrecisionCoordinatesAndAltitude() {
        val sf = ExifLocation.parse("37/1,46/1,2964/100", "N", "122/1,25/1,984/100", "W", "155/10", "0")!!
        assertEquals(37.7749, sf.latitude, 1e-6)
        assertEquals(-122.4194, sf.longitude, 1e-6)
        assertEquals(15.5, sf.altitude!!, 1e-6)

        val deadSea = ExifLocation.parse("31/1,33/1,3240/100", "n", "35/1,28/1,2352/100", "e", "4305/10", "1")!!
        assertEquals(31.559, deadSea.latitude, 1e-5)
        assertEquals(35.4732, deadSea.longitude, 1e-5)
        assertEquals(-430.5, deadSea.altitude!!, 1e-6)

        val noRefAlt = ExifLocation.parse("33/1,52/1,768/100", "S", "151/1,12/1,3348/100", "E", "42/1", null)!!
        assertEquals(-33.8688, noRefAlt.latitude, 1e-5)
        assertEquals(151.2093, noRefAlt.longitude, 1e-5)
        assertEquals(42.0, noRefAlt.altitude!!, 1e-6)

        val zero = ExifLocation.parse("0/1,0/1,0/1", "S", "0/1,0/1,0/1", "W", "0/1", "1")!!
        assertEquals(0.0, zero.latitude, 0.0)
        assertEquals(0.0, zero.longitude, 0.0)
        assertEquals(0.0, zero.altitude!!, 0.0)
        assertEquals(false, java.lang.Double.doubleToRawLongBits(zero.latitude) < 0)
        assertEquals(false, java.lang.Double.doubleToRawLongBits(zero.longitude) < 0)
        assertEquals(false, java.lang.Double.doubleToRawLongBits(zero.altitude) < 0)

        // Out-of-bounds, missing ref, bad denominator, or missing tag return null.
        assertEquals(null, ExifLocation.parse("91/1,0/1,0/1", "N", "0/1,0/1,0/1", "E", null, null))
        assertEquals(null, ExifLocation.parse("0/1,0/1,0/1", "N", "181/1,0/1,0/1", "E", null, null))
        assertEquals(null, ExifLocation.parse("37/1,46/1,2964/100", "X", "122/1,25/1,984/100", "W", null, null))
        assertEquals(null, ExifLocation.parse("37/0,46/1,2964/100", "N", "122/1,25/1,984/100", "W", null, null))
        assertEquals(null, ExifLocation.parse(null, "N", "122/1,25/1,984/100", "W", null, null))
    }

    /** #3689: MediaStore photoAssets reads EXIF GPS via setRequireOriginal when ACCESS_MEDIA_LOCATION is held,
     * skips opening other apps' photos without it, reads the app's own photos without it, and survives fallback errors. */
    @Test fun mediaStorePhotoAssetsReadsExifLocationWithAccessMediaLocationAndOwnership() {
        val app = RuntimeEnvironment.getApplication()
        val dir = java.io.File(app.cacheDir, "photos-loc-test")
        val sfFile = writeExifJpeg(
            java.io.File(dir, "sf.jpg"),
            latDms = "37/1,46/1,2964/100", latRef = "N",
            lonDms = "122/1,25/1,984/100", lonRef = "W",
            alt = "155/10", altRef = "0",
        )
        val deadFile = writeExifJpeg(
            java.io.File(dir, "dead.jpg"),
            latDms = "31/1,33/1,3240/100", latRef = "N",
            lonDms = "35/1,28/1,2352/100", lonRef = "E",
            alt = "4305/10", altRef = "1",
        )
        val noAltFile = writeExifJpeg(
            java.io.File(dir, "syd.jpg"),
            latDms = "33/1,52/1,768/100", latRef = "S",
            lonDms = "151/1,12/1,3348/100", lonRef = "E",
        )
        val plainFile = writeExifJpeg(java.io.File(dir, "plain.jpg"))
        val filesById = mapOf("101" to sfFile, "102" to deadFile, "103" to noAltFile, "104" to plainFile)
        fun makeRows() = arrayOf(
            mapOf(
                MediaStore.Images.Media._ID to 101L, MediaStore.Images.Media.WIDTH to 4, MediaStore.Images.Media.HEIGHT to 4,
                MediaStore.Images.Media.ORIENTATION to 0, MediaStore.Images.Media.DATE_TAKEN to 1781197624000L,
                MediaStore.Images.Media.DATE_ADDED to 1781197624L, MediaStore.Images.Media.OWNER_PACKAGE_NAME to "com.other.camera",
                MediaStore.Images.Media.MIME_TYPE to "image/jpeg", MediaStore.Images.Media.DISPLAY_NAME to "sf.jpg",
                MediaStore.Images.Media.DATE_MODIFIED to 1781197624L, MediaStore.MediaColumns.IS_FAVORITE to 0,
                MediaStore.MediaColumns.GENERATION_MODIFIED to 1L,
            ),
            mapOf(
                MediaStore.Images.Media._ID to 102L, MediaStore.Images.Media.WIDTH to 4, MediaStore.Images.Media.HEIGHT to 4,
                MediaStore.Images.Media.ORIENTATION to 0, MediaStore.Images.Media.DATE_TAKEN to 1781197623000L,
                MediaStore.Images.Media.DATE_ADDED to 1781197623L, MediaStore.Images.Media.OWNER_PACKAGE_NAME to app.packageName,
                MediaStore.Images.Media.MIME_TYPE to "image/jpeg", MediaStore.Images.Media.DISPLAY_NAME to "dead.jpg",
                MediaStore.Images.Media.DATE_MODIFIED to 1781197623L, MediaStore.MediaColumns.IS_FAVORITE to 0,
                MediaStore.MediaColumns.GENERATION_MODIFIED to 2L,
            ),
            mapOf(
                MediaStore.Images.Media._ID to 103L, MediaStore.Images.Media.WIDTH to 4, MediaStore.Images.Media.HEIGHT to 4,
                MediaStore.Images.Media.ORIENTATION to 0, MediaStore.Images.Media.DATE_TAKEN to 1781197622000L,
                MediaStore.Images.Media.DATE_ADDED to 1781197622L, MediaStore.Images.Media.OWNER_PACKAGE_NAME to "com.other.camera",
                MediaStore.Images.Media.MIME_TYPE to "image/jpeg", MediaStore.Images.Media.DISPLAY_NAME to "syd.jpg",
                MediaStore.Images.Media.DATE_MODIFIED to 1781197622L, MediaStore.MediaColumns.IS_FAVORITE to 0,
                MediaStore.MediaColumns.GENERATION_MODIFIED to 3L,
            ),
            mapOf(
                MediaStore.Images.Media._ID to 104L, MediaStore.Images.Media.WIDTH to 4, MediaStore.Images.Media.HEIGHT to 4,
                MediaStore.Images.Media.ORIENTATION to 0, MediaStore.Images.Media.DATE_TAKEN to 1781197621000L,
                MediaStore.Images.Media.DATE_ADDED to 1781197621L, MediaStore.Images.Media.OWNER_PACKAGE_NAME to "com.other.camera",
                MediaStore.Images.Media.MIME_TYPE to "image/jpeg", MediaStore.Images.Media.DISPLAY_NAME to "plain.jpg",
                MediaStore.Images.Media.DATE_MODIFIED to 1781197621L, MediaStore.MediaColumns.IS_FAVORITE to 0,
                MediaStore.MediaColumns.GENERATION_MODIFIED to 4L,
            ),
        )
        Media.answer = { p -> Media.project(p, *makeRows()) }

        // 1. Without ACCESS_MEDIA_LOCATION: only owned photo (102) is opened; others return null without opening.
        val openedWithoutPerm = ArrayList<Uri>()
        Media.openHandler = { uri, _ ->
            openedWithoutPerm += uri
            val file = filesById[uri.lastPathSegment]!!
            android.os.ParcelFileDescriptor.open(file, android.os.ParcelFileDescriptor.MODE_READ_ONLY)
        }
        val withoutPerm = assets().getJSONArray("assets")
        assertEquals(4, withoutPerm.length())
        assertEquals(listOf("102"), openedWithoutPerm.map { it.lastPathSegment })
        assertEquals(true, withoutPerm.getJSONObject(0).isNull("location"))
        val ownLoc = withoutPerm.getJSONObject(1).getJSONObject("location")
        assertEquals(31.559, ownLoc.getDouble("latitude"), 1e-4)
        assertEquals(35.4732, ownLoc.getDouble("longitude"), 1e-4)
        assertEquals(-430.5, ownLoc.getDouble("altitude"), 1e-3)
        assertEquals(true, withoutPerm.getJSONObject(2).isNull("location"))
        assertEquals(true, withoutPerm.getJSONObject(3).isNull("location"))

        // 2. With ACCESS_MEDIA_LOCATION: setRequireOriginal is used and all 3 geotagged photos return location.
        shadowOf(app.packageManager).getInternalMutablePackageInfo(app.packageName).requestedPermissions =
            arrayOf(Manifest.permission.READ_MEDIA_IMAGES, Manifest.permission.ACCESS_MEDIA_LOCATION)
        shadowOf(app).grantPermissions(Manifest.permission.READ_MEDIA_IMAGES, Manifest.permission.ACCESS_MEDIA_LOCATION)
        val openedWithPerm = ArrayList<Uri>()
        Media.openHandler = { uri, _ ->
            openedWithPerm += uri
            val file = filesById[uri.lastPathSegment]!!
            android.os.ParcelFileDescriptor.open(file, android.os.ParcelFileDescriptor.MODE_READ_ONLY)
        }
        val withPerm = assets().getJSONArray("assets")
        assertEquals(4, withPerm.length())
        assertEquals(true, openedWithPerm.all { it.getQueryParameter("requireOriginal") == "1" })
        val sfLoc = withPerm.getJSONObject(0).getJSONObject("location")
        assertEquals(37.7749, sfLoc.getDouble("latitude"), 1e-4)
        assertEquals(-122.4194, sfLoc.getDouble("longitude"), 1e-4)
        assertEquals(15.5, sfLoc.getDouble("altitude"), 1e-3)
        val sydLoc = withPerm.getJSONObject(2).getJSONObject("location")
        assertEquals(-33.8688, sydLoc.getDouble("latitude"), 1e-4)
        assertEquals(151.2093, sydLoc.getDouble("longitude"), 1e-4)
        assertEquals(true, sydLoc.isNull("altitude"))
        assertEquals(true, withPerm.getJSONObject(3).isNull("location"))

        // 3. When setRequireOriginal throws UnsupportedOperationException, owned photo falls back to plain uri
        // while other apps' photos return null without failing the page.
        Media.openHandler = { uri, _ ->
            if (uri.getQueryParameter("requireOriginal") == "1") throw UnsupportedOperationException("no original")
            val file = filesById[uri.lastPathSegment]!!
            android.os.ParcelFileDescriptor.open(file, android.os.ParcelFileDescriptor.MODE_READ_ONLY)
        }
        val fallback = assets().getJSONArray("assets")
        assertEquals(4, fallback.length())
        assertEquals(true, fallback.getJSONObject(0).isNull("location"))
        assertEquals(31.559, fallback.getJSONObject(1).getJSONObject("location").getDouble("latitude"), 1e-4)
        assertEquals(true, fallback.getJSONObject(2).isNull("location"))
        assertEquals(true, fallback.getJSONObject(3).isNull("location"))
    }

    /** #3689: AgentLibrary extracts EXIF GPS coordinates on added photos and returns null when absent. */
    @Test fun agentLibraryExtractsExifLocationOnAddedPhotos() {
        val app = RuntimeEnvironment.getApplication()
        Host.isAgent = true
        val ctx = ExtensionContext(app, "photos")
        val mod = PhotosModule(ctx)
        val lib = ReflectionHelpers.callInstanceMethod<AgentLibrary>(mod, "getLibrary")
        lib.access = "full"
        lib.assets.add(AgentLibrary.Asset("agent-1", tinyPngBytes(), 1, 1, 1781197620000.0, false, "image/png", "agent-1.png"))
        val sfFile = ctx.file("app:/tmp/agent-sf.jpg")!!
        writeExifJpeg(
            sfFile,
            latDms = "37/1,46/1,2964/100", latRef = "N",
            lonDms = "122/1,25/1,984/100", lonRef = "W",
            alt = "155/10", altRef = "0",
        )
        fun call(name: String, args: JSONObject): JSONObject {
            var out: JSONObject? = null
            mod.later(name, args, null, Cause("app")) { out = it }
            return out!!
        }
        val tok = call("photoChanges", JSONObject()).getString("token")
        val id = call("addToPhotoLibrary", JSONObject().put("path", "app:/tmp/agent-sf.jpg")).getString("asset")
        val list = call("photoAssets", JSONObject().put("limit", 10)).getJSONArray("assets")
        val addedRow = list.getJSONObject(0)
        assertEquals(id, addedRow.getString("id"))
        assertEquals(37.7749, addedRow.getJSONObject("location").getDouble("latitude"), 1e-4)
        assertEquals(-122.4194, addedRow.getJSONObject("location").getDouble("longitude"), 1e-4)
        assertEquals(15.5, addedRow.getJSONObject("location").getDouble("altitude"), 1e-3)
        assertEquals(true, list.getJSONObject(1).isNull("location"))

        val chRow = call("photoChanges", JSONObject().put("since", tok)).getJSONArray("added").getJSONObject(0)
        assertEquals(id, chRow.getString("id"))
        assertEquals(37.7749, chRow.getJSONObject("location").getDouble("latitude"), 1e-4)
    }

    /** #3030: AgentLibrary.add allocates monotonic ids past the highest loaded fixture even when earlier fixtures are missing. */
    @Test fun agentLibraryAddStartsPastHighestLoadedFixtureNumber() {
        val app = RuntimeEnvironment.getApplication()
        val lib = AgentLibrary(app.assets) { n ->
            if (n == 6) tinyPngBytes() else throw java.io.IOException("missing fixture $n")
        }
        lib.access = "full"
        assertEquals(listOf("agent-6"), lib.assets.map { it.id })
        val added1 = lib.add(tinyPngBytes(), 100.0) { _, _ -> true }
        val added2 = lib.add(tinyPngBytes2(), 200.0) { _, _ -> true }
        assertEquals("agent-7", added1?.id)
        assertEquals("agent-8", added2?.id)
        assertEquals(listOf("agent-6", "agent-7", "agent-8"), lib.assets.map { it.id })
    }
}
