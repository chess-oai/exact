package dev.exact.canvas

import java.io.File
import java.lang.reflect.Modifier
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements

/**
 * Holds [Requests]'s wire constants to `Request::kind` in `host/painted/src/presenter/requests.rs`,
 * and verifies that with no activity ([Requests.detached]), exact2 still hears back about every
 * kind it waits on. [asked] has a row for every kind exact2 writes (except desktop-only
 * `FileDialog`) and sends each row using the presenter's wire number.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE, shadows = [DetachedRequestsTest.Host::class])
class DetachedRequestsTest {
    /** exact2, as the reader reaches it with no owner: each call that settles something it waits on, with all that
     * names what it settles. */
    @Implements(Native::class, isInAndroidSdk = false)
    class Host {
        companion object {
            val heard = ArrayList<String>()
            @JvmStatic @Implementation fun __staticInitializer__() {}
            @JvmStatic @Implementation fun answer(id: Int, answer: String?) { heard += if (answer == null) "cancel $id" else "answer $id: $answer" }
            @JvmStatic @Implementation fun refuseModule(id: Int, error: String, message: String?) { heard += "refused $id: $error" }
            @JvmStatic @Implementation fun presence(answer: String) { heard += "presence ${JSONObject(answer).getLong("call")}" }
            /** A send's answer carries its ticket; the list that follows it answers nothing. */
            @JvmStatic @Implementation fun activities(report: String) {
                val answer = JSONObject(report)
                if (answer.has("ticket")) heard += "activity ${answer.getLong("ticket")}: ${answer.getInt("status")}"
            }
            @JvmStatic @Implementation fun media(id: Int, slot: Int, generation: Int, session: Long, event: String, payload: String, state: String) {
                heard += "media $id, slot $slot, generation $generation, session $session: $event: $payload"
            }
            @JvmStatic @Implementation fun journal(line: String) { heard += "journal: $line" }
            @JvmStatic @Implementation fun liftEnded(lift: Int, taken: Boolean) { heard += "lift $lift ended, taken $taken" }
        }
    }

    private val owner = Exact.owner
    private val application = Activities.application

    @Before fun begin() {
        Exact.owner = null
        Activities.application = RuntimeEnvironment.getApplication()
    }

    @After fun end() {
        Exact.owner = owner
        Activities.application = application
    }

    /** A string as a request carries it ([Requests.string]). */
    private fun string(text: String): IntArray {
        val bytes = text.toByteArray(Charsets.UTF_8)
        val words = IntArray((bytes.size + 3) / 4)
        bytes.forEachIndexed { i, b -> words[i / 4] = words[i / 4] or ((b.toInt() and 255) shl (8 * (i % 4))) }
        return intArrayOf(bytes.size) + words
    }

    private class Ask(val constant: String, val words: IntArray, vararg val heard: String)

    /** Each kind by its variant in `presenter::Request`: its matching constant in [Requests], its
     * words as exact2 writes them (`requests::encode`) in request [ID], and what exact2 hears of
     * it with no activity: nothing for a kind it waits on nothing for. */
    private val asked = mapOf(
        "Open" to Ask("OPEN", string("https://example.com/"), "answer $ID: failed"),
        "Share" to Ask("SHARE", intArrayOf(0b010) + string("") + string("A note") + string(""), "answer $ID: activity unavailable"),
        "ShowFile" to Ask("SHOW_FILE", string("app:/data/report.pdf") + string("Report"), "answer $ID: activity unavailable"),
        // A picker is cancelled when it is dismissed: any text would be the control's new value.
        "Pick" to Ask("PICK", intArrayOf(7) + string("date") + string("2026-12-04") + string("") + string("") + string("") + intArrayOf(0, 0), "cancel $ID"),
        "Files" to Ask("FILES", intArrayOf(7, 0, 0), "answer $ID: file picker: activity unavailable"),
        "Auth" to Ask("AUTH", string("https://example.com/authorize") + string("https://example.com/callback") + string("state") + intArrayOf(0), "answer $ID: cancelled"),
        // The extensions outlive the activity and answer for themselves: here, that no module takes the call.
        "Module" to Ask("MODULE", string("""{"op":"ping"}"""), "refused $ID: NotSupportedError"),
        // A check that is no person's act is refused before any authenticator is asked.
        "Presence" to Ask("PRESENCE", string("""{"call":5}"""), "presence 5"),
        "Activity" to Ask("ACTIVITY", string("""{"ticket":6,"command":"unknown","args":[]}"""), "activity 6: 400"),
        // Node 7's allocation, slot 1 of generation 2, in the session whose low word is 3 and high word 4.
        "VideoPictureInPicture" to Ask("VIDEO_PICTURE", intArrayOf(7, 1, 2, 3, 4),
            "media 7, slot 1, generation 2, session ${3L or (4L shl 32)}: pictureinpictureerror: activity unavailable"),
        // Node 7's box and finger, no service, its text, no URL, file, formatted text or picture, and lift 8.
        "Drag" to Ask("DRAG", intArrayOf(7, 10, 20, 30, 40, 15, 25, 0) + string("A note") + string("") + intArrayOf(0) + string("") + intArrayOf(0, 8),
            "journal: drag: not begun: activity unavailable", "lift 8 ended, taken false"),
        // These end a wait of the reader's own.
        "AuthEnd" to Ask("AUTH_END", intArrayOf(40)),
        "CancelPicture" to Ask("CANCEL_PICTURE", intArrayOf(40)),
        // The rest are told: exact2 waits on nothing for them.
        "Haptic" to Ask("HAPTIC", intArrayOf(1)),
        "Copy" to Ask("COPY", string("A note")),
        "Back" to Ask("BACK", intArrayOf(1)),
        "Keyboard" to Ask("KEYBOARD", intArrayOf(1, 0)),
        "Surface" to Ask("SURFACE", intArrayOf(1, 0)),
        "KeepScreenOn" to Ask("KEEP_SCREEN_ON", intArrayOf(1)),
        "Hatch" to Ask("HATCH", intArrayOf(6, 1)),
        "Orientation" to Ask("ORIENTATION", intArrayOf(0)),
        "PadInput" to Ask("PAD_INPUT", intArrayOf(1)),
        "SurfaceHaptic" to Ask("SURFACE_HAPTIC", intArrayOf(7) + string("{}")),
        "Sound" to Ask("SOUND", string("""{"ops":[]}""")),
        "Assets" to Ask("ASSETS", string("")),
        "WindowTitle" to Ask("WINDOW_TITLE", string("Inbox")),
    )

    @Test fun everyKindExact2WaitsOnIsAnsweredWithNoActivity() {
        val presenterKinds = parseRequestKinds(File("../../painted/src/presenter/requests.rs").readText()) - "FileDialog"
        assertEquals("every kind exact2 writes has a row in `asked`", presenterKinds.keys.sorted(), asked.keys.sorted())

        val readerKinds = Requests::class.java.declaredFields
            .filter { Modifier.isStatic(it.modifiers) && it.type == Int::class.javaPrimitiveType }
            .associate { it.name to it.getInt(null) }
        val expectedReader = asked.entries.associate { (variant, ask) ->
            ask.constant to presenterKinds.getValue(variant)
        }
        assertEquals("`Requests` constants must match `Request::kind`", expectedReader, readerKinds)

        val heard = asked.mapValues { (variant, ask) ->
            Host.heard.clear()
            Requests.detached(intArrayOf(presenterKinds.getValue(variant), ID, ask.words.size) + ask.words, null)
            Host.heard.toList()
        }
        assertEquals(asked.mapValues { it.value.heard.toList() }, heard)
    }

    @Test fun requestKindParserRejectsOrPatternsAndNonSingleMatchBodies() {
        assertThrows(AssertionError::class.java) {
            parseRequestKinds(
                """
                impl Request {
                    fn kind(&self) -> i32 {
                        match self {
                            Request::Open(_) | Request::Share(_) => 1,
                        }
                    }
                }
                """.trimIndent(),
            )
        }
        assertThrows(AssertionError::class.java) {
            parseRequestKinds(
                """
                impl Request {
                    fn kind(&self) -> i32 {
                        let extra = 0;
                        match self {
                            Request::Open(_) => 1,
                        }
                    }
                }
                """.trimIndent(),
            )
        }
        assertThrows(AssertionError::class.java) {
            parseRequestKinds(
                """
                impl Request {
                    fn kind(&self) -> i32 {
                        match self {
                            Request::Open(_) => 1,
                        }
                        match self {
                            Request::Share(_) => 4,
                        }
                    }
                }
                """.trimIndent(),
            )
        }
        assertThrows(AssertionError::class.java) {
            parseRequestKinds(
                """
                impl Request {
                    fn kind(&self) -> i32 {
                        match self {
                            Request::Open(_) if true => 1,
                        }
                    }
                }
                """.trimIndent(),
            )
        }
        assertThrows(AssertionError::class.java) {
            parseRequestKinds(
                """
                impl Request {
                    fn kind(&self) -> i32 {
                        match self {
                            Request::Open(_) => 1,
                            _ => 99,
                        }
                    }
                }
                """.trimIndent(),
            )
        }
        assertThrows(AssertionError::class.java) {
            parseRequestKinds(
                """
                impl Request {
                    fn kind(&self) -> i32 {
                        match self {
                            Request::Open(_) => 1,
                            Request::Share(_) => 1,
                        }
                    }
                }
                """.trimIndent(),
            )
        }
    }

    internal companion object {
        const val ID = 41
        private val ARM = Regex("""Request::([A-Z][A-Za-z0-9_]*)(?:\([^|{}]*\)|\{[^|{}]*\})?\s*=>\s*(\d+),""")

        /**
         * Reads every arm of `Request::kind` from `requests.rs`. Accepts only a body that is a
         * single `match self { ... }` of single-variant arms (`Request::Name(...) => number,`),
         * rejecting code before or after the match, or-patterns, guards, wildcards, and duplicate
         * variants or numbers.
         */
        fun parseRequestKinds(source: String): Map<String, Int> {
            val sig = "fn kind(&self) -> i32 {"
            val start = source.indexOf(sig)
            if (start < 0) throw AssertionError("`Request::kind` not found")
            if (source.indexOf(sig, start + sig.length) >= 0) {
                throw AssertionError("more than one `fn kind(&self) -> i32` found")
            }
            val fnBody = braceSlice(source, start + sig.length - 1).trimLines()
            if (fnBody.size < 3 || fnBody.first() != "match self {" || fnBody.last() != "}") {
                throw AssertionError("`Request::kind` body must be a single `match self { ... }`")
            }
            val read = fnBody.subList(1, fnBody.size - 1).map { line ->
                val parts = ARM.matchEntire(line)
                    ?: throw AssertionError("an arm of `Request::kind` this test cannot read: $line")
                parts.groupValues[1] to parts.groupValues[2].toInt()
            }
            assertEquals(
                "variants with more than one arm in `Request::kind`",
                emptySet<String>(),
                read.groupBy { it.first }.filterValues { it.size > 1 }.keys,
            )
            assertEquals(
                "numbers `Request::kind` gives more than one variant",
                emptySet<Int>(),
                read.groupBy { it.second }.filterValues { it.size > 1 }.keys,
            )
            return read.toMap()
        }

        private fun braceSlice(source: String, openBrace: Int): String {
            var depth = 0
            var i = openBrace
            while (i < source.length) {
                if (source[i] == '/' && i + 1 < source.length && source[i + 1] == '/') {
                    val nl = source.indexOf('\n', i + 2)
                    i = if (nl < 0) source.length else nl + 1
                    continue
                }
                when (source[i]) {
                    '{' -> depth++
                    '}' -> {
                        depth--
                        if (depth == 0) return source.substring(openBrace + 1, i)
                    }
                }
                i++
            }
            throw AssertionError("unclosed brace in `Request::kind`")
        }

        private fun String.trimLines(): List<String> =
            lines().map { it.trim() }.filter { it.isNotEmpty() && !it.startsWith("//") }
    }
}
