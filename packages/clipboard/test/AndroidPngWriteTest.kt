package exact.clipboard

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.ContextWrapper
import android.content.pm.PackageManager
import android.content.pm.ProviderInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.net.Uri
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.TransactionTooLargeException
import android.system.Os
import android.system.StructPollfd
import dev.exact.canvas.AgentClipboard
import dev.exact.canvas.Cause
import dev.exact.canvas.ExtensionContext
import dev.exact.canvas.ExtensionInvokeTest.Host
import dev.exact.canvas.Extensions
import dev.exact.canvas.Files
import dev.exact.canvas.Native
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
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
import org.robolectric.shadows.ShadowContentResolver
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.RandomAccessFile
import java.util.Base64
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Android `image/png` clipboard writes (LLP 1133.006 D2, D5, D7, expo/exact#1588 part 3). */
@RunWith(RobolectricTestRunner::class)
@Config(
    sdk = [34],
    manifest = Config.NONE,
    shadows = [Host::class, AndroidWriteTest.Board::class, AndroidPngWriteTest.AppStorage::class, AndroidPngWriteTest.ReadyFile::class],
)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class AndroidPngWriteTest {
    @Implements(Os::class)
    class ReadyFile {
        companion object {
            @JvmStatic @Implementation fun poll(fds: Array<StructPollfd>, timeout: Int): Int = fds.size
        }
    }

    @Implements(Native::class, isInAndroidSdk = false)
    class AppStorage {
        companion object {
            lateinit var root: File
            var underAgent = false
            var lastState: JSONObject? = null
            @JvmStatic @Implementation fun __staticInitializer__() {}
            @JvmStatic @Implementation fun underAgent(name: String): Boolean = underAgent && name == "clipboard"
            @JvmStatic @Implementation fun changed(topic: String) {
                if (topic.startsWith("exact-state:")) {
                    lastState = JSONObject(topic.removePrefix("exact-state:")).getJSONObject("state")
                }
            }
            @JvmStatic @Implementation fun appRoot(index: Int): String = when (index) {
                2 -> File(root, "tmp").apply { mkdirs() }.path
                else -> root.path
            }
            @JvmStatic @Implementation fun openApp(path: String): ParcelFileDescriptor? {
                val file = File(root, path.removePrefix("app:/")).takeIf(Files::regular) ?: return null
                return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
            }
        }
    }

    companion object {
        // Fixture PNGs (packages/clipboard/test/fixture/app.ts):
        // 8×8 red PNG with a tEXt chunk that sanitized write strips;
        // 8×8 APNG with red default image and green frame 0;
        // 9000×9000 PNG over the 64,000,000-pixel bound;
        // 33-byte header declaring 0xffffffff × 0xffffffff.
        private const val RED_B64 = "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAKHRFWHRDb21tZW50AG1ldGFkYXRhIGEgc2FuaXRpemVkIHdyaXRlIGRyb3BzdXr2SAAAABFJREFUeNpj+M/AgBUxDC0JACj/P8HOd8hPAAAAAElFTkSuQmCC"
        private const val APNG_B64 = "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAACGFjVEwAAAACAAAAAPONk3AAAAARSURBVHjaY/jPwIAVMQwtCQAo/z/BznfITwAAABpmY1RMAAAAAAAAAAgAAAAIAAAAAAAAAAAAAQAKAADyTrpiAAAAFGZkQVQAAAABeNpjYPjPgB0NLQkA6TA/wSwJCQUAAAAaZmNUTAAAAAIAAAAIAAAACAAAAAAAAAAAAAEACgAAH9hpiwAAABRmZEFUAAAAA3jaY2Bg+I8DDSkJAKlwP8EZfwA/AAAAAElFTkSuQmCC"
        private const val BIG_B64 = "iVBORw0KGgoAAAANSUhEUgAAIygAACMoCAIAAADit+XtAAAAC0lEQVR4nGNggAEAAAoAAX+AdF4AAAAASUVORK5CYII="
        private const val HUGE_HEADER_B64 = "iVBORw0KGgoAAAANSUhEUv//////////CAIAAABdlLlp"
    }

    private val window = Robolectric.buildActivity(Activity::class.java).setup()
    private val activity = window.get()
    private val board = activity.getSystemService(ClipboardManager::class.java)
    private lateinit var filesProvider: Files
    private lateinit var context: ExtensionContext
    private lateinit var module: ClipboardModule

    @Before fun setup() {
        AppStorage.root = File(activity.cacheDir, "png-write-app").apply { Files.removeTree(this); mkdirs() }
        AppStorage.underAgent = false
        AppStorage.lastState = null
        Files.removeTree(Files.clipboardDir(activity))
        Files.removeTree(Files.clipboardSessionDir(activity))
        val authority = "${activity.packageName}.exact.files"
        val info = ProviderInfo().apply {
            packageName = activity.packageName
            name = Files::class.java.name
            applicationInfo = activity.applicationInfo
            this.authority = authority
            exported = false
            grantUriPermissions = true
        }
        shadowOf(activity.packageManager).addOrUpdateProvider(info)
        filesProvider = Robolectric.buildContentProvider(Files::class.java).create(info).get()
        ShadowContentResolver.registerProviderInternal(authority, filesProvider)
        val app = object : ContextWrapper(activity.applicationContext) {
            override fun getContentResolver(): ContentResolver = ContentResolver.wrap(filesProvider)
            override fun checkUriPermission(uri: Uri, pid: Int, uid: Int, flags: Int) = PackageManager.PERMISSION_GRANTED
        }
        context = ExtensionContext(app, "clipboard")
        module = ClipboardModule(context)
        Extensions.front = { activity }
        window.windowFocusChanged(true)
    }

    @After fun teardown() {
        module.destroy {}
        Extensions.front = { null }
        AndroidWriteTest.Board.failure = null
        Files.removeTree(Files.clipboardDir(activity))
        Files.removeTree(Files.clipboardSessionDir(activity))
    }

    private fun appFile(rel: String, bytes: ByteArray): String {
        val file = File(AppStorage.root, rel)
        file.parentFile!!.mkdirs()
        file.writeBytes(bytes)
        return "app:/$rel"
    }

    private fun call(name: String, args: JSONObject = JSONObject()): JSONObject {
        var result: JSONObject? = null
        module.later(name, args) { result = it }
        return settle { result }
    }

    private fun write(item: JSONObject) = call("write", JSONObject().put("data", JSONArray().put(item)))
    private fun refusal(answer: JSONObject) = "${answer.optString("error")}: ${answer.optString("message")}"

    private fun <T> settle(answer: () -> T?): T {
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
        while (System.nanoTime() < end) {
            shadowOf(Looper.getMainLooper()).idle()
            answer()?.let { return it }
            Thread.sleep(5)
        }
        throw AssertionError("no answer")
    }

    private fun decodeUri(uri: Uri): Pair<ByteArray, Bitmap> {
        val bytes = filesProvider.openFile(uri, "r").use { ParcelFileDescriptor.AutoCloseInputStream(it).readBytes() }
        val bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)!!
        return bytes to bmp
    }

    @Test fun pathAndBytesWriteIdenticalSanitizedPngAndApngWritesGreenFrame0() {
        val redBytes = Base64.getDecoder().decode(RED_B64)
        val redPath = appFile("tmp/copy/red.png", redBytes)
        val apngPath = appFile("tmp/copy/anim.png", Base64.getDecoder().decode(APNG_B64))

        assertEquals("{}", write(JSONObject().put("image/png", redPath)).toString())
        val clip1 = board.primaryClip!!
        assertEquals(listOf("image/png"), (0 until clip1.description.mimeTypeCount).map(clip1.description::getMimeType))
        val uri1 = clip1.getItemAt(0).uri!!
        assertNull(clip1.getItemAt(0).text)
        assertTrue(uri1.toString().startsWith("content://${activity.packageName}.exact.files/clipboard/"))
        assertEquals("image/png", filesProvider.getType(uri1))
        val (out1, bmp1) = decodeUri(uri1)
        assertEquals(8, bmp1.width)
        assertEquals(8, bmp1.height)
        assertEquals(Color.RED, bmp1.getPixel(0, 0))
        assertFalse("tEXt metadata must be stripped", out1.toString(Charsets.ISO_8859_1).contains("tEXt"))

        // Inline base64 bytes produce the exact same sanitized PNG bytes.
        assertEquals("{}", write(JSONObject().put("image/png", JSONObject().put("base64", RED_B64))).toString())
        val (out2, _) = decodeUri(board.primaryClip!!.getItemAt(0).uri!!)
        assertTrue("path and inline bytes sanitize to identical PNG", out1.contentEquals(out2))

        // APNG writes frame 0 (green), not its red default poster.
        assertEquals("{}", write(JSONObject().put("image/png", apngPath)).toString())
        val uri3 = board.primaryClip!!.getItemAt(0).uri!!
        val (out3, bmp3) = decodeUri(uri3)
        assertEquals(Color.GREEN, bmp3.getPixel(0, 0))
        assertFalse(out1.contentEquals(out3))
    }

    @Test fun mixedImageWithTextAndHtmlLandsAndRoundTripsThroughReadAndProbes() {
        val redPath = appFile("tmp/copy/red.png", Base64.getDecoder().decode(RED_B64))
        assertEquals("{}", write(JSONObject().put("image/png", redPath).put("text/plain", "https://example.com/red.png")).toString())
        val clip = board.primaryClip!!
        assertEquals(listOf("image/png", "text/plain"), (0 until clip.description.mimeTypeCount).map(clip.description::getMimeType))
        assertEquals("https://example.com/red.png", clip.getItemAt(0).text.toString())
        assertTrue(clip.getItemAt(0).uri!!.toString().startsWith("content://${activity.packageName}.exact.files/clipboard/"))

        // read() and readText() read back our own Files/clipboard PNG + text cleanly.
        assertEquals("https://example.com/red.png", call("readText").getString("exact:answer"))
        val readRows = call("read").getJSONArray("exact:answer")
        assertEquals(1, readRows.length())
        val row = readRows.getJSONObject(0)
        assertEquals("https://example.com/red.png", row.getString("text/plain"))
        val copiedPath = row.getString("image/png")
        assertTrue(copiedPath.startsWith("app:/tmp/clipboard-") && copiedPath.endsWith(".png"))
        val decoded = BitmapFactory.decodeFile(File(context.temporary, copiedPath.removePrefix("app:/tmp/")).path)
        assertEquals(8, decoded.width)
        assertEquals(Color.RED, decoded.getPixel(0, 0))

        // Image + HTML without plain text derives plain text and keeps HTML beside the PNG URI.
        assertEquals("{}", write(JSONObject().put("image/png", redPath).put("text/html", "<b>Caption</b>")).toString())
        val htmlClip = board.primaryClip!!
        assertEquals(listOf("image/png", "text/html"), (0 until htmlClip.description.mimeTypeCount).map(htmlClip.description::getMimeType))
        assertEquals("Caption", htmlClip.getItemAt(0).text.toString())
        assertEquals("<b>Caption</b>", htmlClip.getItemAt(0).htmlText)
        assertTrue(htmlClip.getItemAt(0).uri != null)
    }

    @Test fun invalidOversizedAndBinderRefusalsPreservePriorClipAndCachedFiles() {
        val redPath = appFile("tmp/copy/red.png", Base64.getDecoder().decode(RED_B64))
        assertEquals("{}", write(JSONObject().put("image/png", redPath)).toString())
        val keptUri = board.primaryClip!!.getItemAt(0).uri!!
        val keptFiles = Files.clipboardDir(activity).listFiles()!!.toSet()

        // Non-PNG bytes and JPEG bytes refuse with "not a PNG".
        assertEquals("DataError: not a PNG", refusal(write(JSONObject().put("image/png", JSONObject().put("base64", Base64.getEncoder().encodeToString("not a png".toByteArray()))))))
        val jpegOut = ByteArrayOutputStream()
        Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888).apply {
            compress(Bitmap.CompressFormat.JPEG, 90, jpegOut)
            recycle()
        }
        assertEquals("DataError: not a PNG", refusal(write(JSONObject().put("image/png", JSONObject().put("base64", Base64.getEncoder().encodeToString(jpegOut.toByteArray()))))))

        // 9000×9000 header and 0xffffffff header refuse before decoding.
        val bigPath = appFile("tmp/copy/big.png", Base64.getDecoder().decode(BIG_B64))
        assertEquals("DataError: too large: 9000×9000 is over 64,000,000 pixels", refusal(write(JSONObject().put("image/png", bigPath))))
        assertEquals("DataError: not a PNG", refusal(write(JSONObject().put("image/png", JSONObject().put("base64", HUGE_HEADER_B64)))))

        // Missing path, >64 MiB path, >2 MiB inline bytes, and bad shapes refuse cleanly.
        assertEquals("NotFoundError: no file at app:/tmp/copy/missing.png", refusal(write(JSONObject().put("image/png", "app:/tmp/copy/missing.png"))))
        val hugeFile = File(AppStorage.root, "tmp/copy/over64.png").apply {
            parentFile!!.mkdirs()
            RandomAccessFile(this, "rw").use { it.setLength(MAX_IMAGE_BYTES + 1L) }
        }
        assertEquals("DataError: too large: app:/tmp/copy/over64.png is over 64 MiB", refusal(write(JSONObject().put("image/png", "app:/tmp/copy/over64.png"))))
        hugeFile.delete()
        val over2MiB = Base64.getEncoder().encodeToString(ByteArray(MOST_IMAGE_BYTES_INLINE + 1))
        assertEquals("DataError: image/png is over 2 MiB as bytes: pass an app:/ path", refusal(write(JSONObject().put("image/png", JSONObject().put("base64", over2MiB)))))
        assertEquals("TypeError: image/png is an app:/ path or bytes", refusal(write(JSONObject().put("image/png", 42))))
        assertEquals("TypeError: image/png is an app:/ path or bytes", refusal(write(JSONObject().put("image/png", JSONObject().put("base64", "%%%not-base64%%%")))))

        // Parcel bound counts URI + text + label; Binder failure discards only the newly staged file.
        val nearLimit = "a".repeat(MOST_PARCEL / 2 - 10)
        assertEquals("DataError: $OVER_PARCEL", refusal(write(JSONObject().put("image/png", redPath).put("text/plain", nearLimit))))
        AndroidWriteTest.Board.failure = RuntimeException(TransactionTooLargeException("too large"))
        assertEquals("DataError: the clipboard item is too large for Binder", refusal(write(JSONObject().put("image/png", redPath))))
        AndroidWriteTest.Board.failure = SecurityException("denied")
        assertEquals("NotAllowedError: clipboard access was denied", refusal(write(JSONObject().put("image/png", redPath))))

        // Prior clip and its staged file remain untouched and readable.
        assertEquals(keptUri, board.primaryClip!!.getItemAt(0).uri)
        assertEquals(keptFiles, Files.clipboardDir(activity).listFiles()!!.toSet())
        assertEquals(Color.RED, decodeUri(keptUri).second.getPixel(0, 0))
    }

    @Test fun cancelledAndSupersededPngWritesLeaveNoStagedFiles() {
        val redPath = appFile("tmp/copy/red.png", Base64.getDecoder().decode(RED_B64))
        val release = CountDownLatch(1)
        val started = CountDownLatch(1)
        writeWorker.execute { started.countDown(); release.await(10, TimeUnit.SECONDS) }
        assertTrue(started.await(10, TimeUnit.SECONDS))
        val answers = mutableMapOf<Int, JSONObject>()
        module.later("write", JSONObject().put("data", JSONArray().put(JSONObject().put("image/png", redPath))), null, Cause("app", request = 11)) { answers[11] = it }
        module.cancel(11)
        assertEquals("AbortError: the call was let go", refusal(answers.getValue(11)))
        release.countDown()
        writeWorker.submit {}.get(10, TimeUnit.SECONDS)
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(Files.clipboardDir(activity).listFiles().orEmpty().isEmpty())
    }

    @Test
    @Config(
        sdk = [34],
        manifest = Config.NONE,
        shadows = [Host::class, AndroidWriteTest.Board::class, AndroidPngWriteTest.AppStorage::class, AndroidPngWriteTest.ReadyFile::class, AndroidProbeTest.AgentEnv::class],
    )
    fun agentClipboardStoresImageSeparatelyProbesAndReadsBack() {
        AppStorage.underAgent = true
        assertTrue(AgentClipboard.active)
        Extensions.started()
        Extensions.resumed()
        Extensions.windowFocusChanged(true)
        shadowOf(activity.getSystemService(android.app.KeyguardManager::class.java)).setIsDeviceLocked(false)
        context = ExtensionContext(context.application, "clipboard")
        module = ClipboardModule(context)
        try {
            val redPath = appFile("tmp/copy/red.png", Base64.getDecoder().decode(RED_B64))
            assertEquals("{}", write(JSONObject().put("image/png", redPath).put("text/plain", "caption")).toString())
            assertTrue("real clipboard dir stays untouched under agent", Files.clipboardDir(activity).listFiles().orEmpty().isEmpty())
            val disclosed = AppStorage.lastState!!.getJSONObject("lastWrite")
            assertEquals("memory", disclosed.getString("pasteboard"))
            assertEquals(8, disclosed.getJSONObject("image").getInt("width"))
            assertEquals(8, disclosed.getJSONObject("image").getInt("height"))
            assertEquals(64, disclosed.getJSONObject("image").getString("sha256").length)
            val sessionFile = AgentClipboard.image!!
            assertEquals(Files.clipboardSessionDir(activity), sessionFile.parentFile)
            assertTrue(sessionFile.exists())
            assertTrue(call("has", JSONObject().put("type", "image/png")).getBoolean("exact:answer"))
            assertTrue(call("has", JSONObject().put("type", "text/plain")).getBoolean("exact:answer"))

            val rows = call("read").getJSONArray("exact:answer")
            assertEquals(1, rows.length())
            assertEquals("caption", rows.getJSONObject(0).getString("text/plain"))
            val outPath = rows.getJSONObject(0).getString("image/png")
            assertTrue(outPath.startsWith("app:/tmp/clipboard-") && outPath.endsWith(".png"))
            assertEquals(Color.RED, BitmapFactory.decodeFile(File(context.temporary, outPath.removePrefix("app:/tmp/")).path).getPixel(0, 0))

            // Filtered reads respect requested types on AgentClipboard too (#3239 + #1588).
            val imgOnly = call("read", JSONObject().put("types", JSONArray().put("image/png"))).getJSONArray("exact:answer")
            assertEquals(1, imgOnly.length())
            assertFalse(imgOnly.getJSONObject(0).has("text/plain"))
            assertTrue(imgOnly.getJSONObject(0).has("image/png"))
            val textOnly = call("read", JSONObject().put("types", JSONArray().put("text/plain"))).getJSONArray("exact:answer")
            assertEquals(1, textOnly.length())
            assertEquals("caption", textOnly.getJSONObject(0).getString("text/plain"))
            assertFalse(textOnly.getJSONObject(0).has("image/png"))

            // copyText replaces the agent clipboard and deletes the old session PNG file.
            AgentClipboard.copy(activity, "App", "plain")
            assertNull(AgentClipboard.image)
            assertFalse(sessionFile.exists())
            assertFalse(call("has", JSONObject().put("type", "image/png")).getBoolean("exact:answer"))
        } finally {
            AppStorage.underAgent = false
            Extensions.paused()
            Extensions.stopped(false)
        }
    }
}
