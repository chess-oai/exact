package exact.clipboard

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

/**
 * The text/html vectors (`html-vectors.json`, LLP 1133.006 D1, expo/exact#1588): what Android's tokenizer writes or
 * refuses for each, beside what the web host (`web/index.js`, Chromium) and Apple (`apple/Clipboard.swift`, libxml2)
 * wrote for the same input, as `html-vectors.mjs` records them. Android never keeps text or an `href` the web drops;
 * it may refuse instead. What it writes reads back unchanged and holds only the allowlist's elements.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29, 34], manifest = Config.NONE)
class AndroidHtmlTest {
    private companion object {
        /** The sample's links that Chromium keeps and Node and Android drop (an IPv4 tail with a leading zero or a hex part,
         * kept by Chromium against WHATWG): 114 authorities of part a and 8 of part c, each as http and mailto. */
        const val IPV6_CHROMIUM_ONLY = 244
    }
    private val vectors = JSONArray(File("../../../packages/clipboard/test/html-vectors.json").readText())
    private val allowed = ("a b blockquote br caption code dd del div dl dt em h1 h2 h3 h4 h5 h6 hr i ins kbd li mark ol p pre s " +
        "small span strong sub sup table tbody td th thead tfoot tr u ul").split(" ").toSet()

    private fun android(input: String): JSONObject = try {
        val clean = sanitizeHtml(input)
        JSONObject().put("html", clean.html).put("text", clean.text)
    } catch (e: HtmlRefusal) {
        JSONObject().put("refused", e.message)
    }

    /** The text a reader shows of [html], white space aside, with a lone surrogate read as U+FFFD. */
    private fun shown(html: String) = html.replace(Regex("<[^>]*>"), "").replace("&lt;", "<").replace("&gt;", ">")
        .replace("&nbsp;", "\u00a0").replace("&quot;", "\"").replace("&amp;", "&").replace(Regex("\\s+"), "")
        .replace(Regex("[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]"), "\uFFFD")

    /** Whether [part]'s characters are in [whole], in order. */
    private fun within(part: String, whole: String): Boolean {
        var j = 0
        for (c in part) { j = whole.indexOf(c, j); if (j < 0) return false; j++ }
        return true
    }

    private fun hrefs(html: String) = Regex("href=\"([^\"]*)\"").findAll(html).map { it.groupValues[1] }.toList()

    @Test fun eachVectorWritesWhatItRecordsAndKeepsNothingTheWebDrops() {
        val wrong = mutableListOf<String>()
        for (i in 0 until vectors.length()) {
            val v = vectors.getJSONObject(i)
            val name = v.getString("name")
            val got = android(v.getString("input"))
            val want = v.getJSONObject("android")
            if (want.has("refused")) {
                if (!got.has("refused") || !got.getString("refused").contains(want.getString("refused")))
                    wrong += "$name: wants a refusal (${want.getString("refused")}), got $got"
                continue
            }
            if (got.has("refused")) { wrong += "$name: refused ${got.getString("refused")}"; continue }
            val html = got.getString("html")
            if (html != want.getString("html") || got.getString("text") != want.getString("text")) wrong += "$name: got $got"
            val web = v.get("web") as? String ?: continue
            if (!within(shown(html), shown(web))) wrong += "$name: keeps text the web drops: ${shown(html)} / ${shown(web)}"
            if (!hrefs(web).containsAll(hrefs(html))) wrong += "$name: keeps an href the web drops: ${hrefs(html)} / ${hrefs(web)}"
        }
        assertEquals(wrong.joinToString("\n"), 0, wrong.size)
    }

    @Test fun sanitizingIsLinearInItsInput() {
        // Each comment or script once scanned the rest of the input: 15.8 s and 6.7 s at 1 MiB.
        for (unit in listOf("<!--x-->", "<script>x</script>", "<style>x</style>", "<b>x</b>")) {
            val input = unit.repeat((1 shl 20) / unit.length)
            val start = System.nanoTime()
            sanitizeHtml(input)
            val seconds = (System.nanoTime() - start) / 1e9
            assertTrue("$unit × ${input.length / unit.length}: $seconds s", seconds < 3)
        }
    }

    @Test fun aNumericHostOfAMegabyteCostsOnePass() {
        // BigInteger parsed each part whole: 11.4 s decimal, 35.1 s hex, 9.2 s octal near 1 MiB.
        for (host in listOf("9", "0x" + "f", "0" + "7")) {
            val digits = host + host.last().toString().repeat((1 shl 20) - 64)
            val start = System.nanoTime()
            sanitizeHtml("<a href=\"http://$digits/\">x</a>")
            val seconds = (System.nanoTime() - start) / 1e9
            assertTrue("${host.take(2)}…: $seconds s", seconds < 1)
        }
    }

    @Test fun aHostThatSlowsUts46IsRefusedBeforeIt() {
        // ICU's nameToASCII is super-linear in these: 30–41 s, 8.5 s and 16 s before the host was bounded.
        val shapes = mapOf(
            "combining marks" to "a" + "\u0301\u0316".repeat(65_536),
            "one long Han label" to "\u4f8b".repeat(349_000),
            "many short expanding labels" to "\u05d0.".repeat((1 shl 20) / 2),
            "a megabyte of letters" to "a".repeat(1 shl 20),
            "percent-encoded letters" to "%C3%A9".repeat((1 shl 20) / 6),
        )
        for ((shape, host) in shapes) {
            val start = System.nanoTime()
            val out = sanitizeHtml("<a href=\"http://$host/\">x</a>").html
            val seconds = (System.nanoTime() - start) / 1e9
            assertTrue("$shape: $seconds s", seconds < 1)
            assertEquals(shape, "<a>x</a>", out)
        }
    }

    @Test fun aMegabyteOfMappedPunycodeLinksIsRefusedInOnePass() {
        // Each host `xn--ksa` and 246 letters UTS 46 maps to several: 3.3–5.1 s at 1 MiB before an input label had to be
        // spelled `xn--` in ASCII.
        for (letter in listOf("\u2167", "\u2177", "\u3389")) {
            val link = "<a href=\"http://xn--ksa${letter.repeat(246)}/\">x</a>"
            val input = link.repeat((1 shl 20) / link.length)
            val start = System.nanoTime()
            val out = sanitizeHtml(input).html
            val seconds = (System.nanoTime() - start) / 1e9
            assertTrue("$letter: $seconds s", seconds < 1)
            assertEquals("<a>x</a>".repeat((1 shl 20) / link.length), out)
        }
    }

    @Test fun theseLinkShapesStayBounded() {
        // Hosts up to the 253 cap, repeated to 1 MiB. `a` and 126 pairs of U+0F73 U+0316 took 3.0–3.6 s on an M5 Mac
        // while it was normalized; it is now refused for its run of marks. Runs of 30 marks pass the mark check, are
        // refused later and take about 0.6 s on an M5 Mac (~1 s on a loaded x86_64 runner). These are not the slowest
        // inputs: runs of marks split by a character UTS 46 removes (U+00AD, U+200B) reach UTS 46 as longer runs and
        // take up to 1.8 s. The time stays linear in the input.
        val marks = "a" + "\u0f73\u0316".repeat(15)
        val shapes = mapOf(
            "a + (U+0F73 U+0316)×126" to "a" + "\u0f73\u0316".repeat(126),
            "a + (U+0344 U+0316)×126" to "a" + "\u0344\u0316".repeat(126),
            "runs of 30 marks to 253" to marks.repeat(253 / marks.length),
            "253 letters" to "a".repeat(253),
            "253 Han characters" to "\u4f8b".repeat(253),
            "xn--ksa + 246 of U+2167" to "xn--ksa" + "\u2167".repeat(246),
            "valid punycode labels to 253" to "xn--mnchen-3ya.".repeat(253 / 15),
        )
        for ((shape, host) in shapes) {
            val link = "<a href=\"http://$host/\">x</a>"
            val input = link.repeat((1 shl 20) / link.length)
            val start = System.nanoTime()
            sanitizeHtml(input)
            val seconds = (System.nanoTime() - start) / 1e9
            assertTrue("$shape: $seconds s", seconds < 3)
        }
    }

    @Test fun aCancelledSanitizeStops() {
        var checks = 0
        try {
            sanitizeHtml("<b>x</b>".repeat(10_000)) { if (++checks > 10) throw android.os.OperationCanceledException() }
            throw AssertionError("it ran to the end")
        } catch (_: android.os.OperationCanceledException) {}
        assertEquals(11, checks)
    }

    @Test fun tableCellParagraphsAndDecodedCarriageReturnsDeriveCleanPlainText() {
        assertEquals("a\tb", sanitizeHtml("<table><tr><td><p>a</p></td><td><p>b</p></td></tr></table>").text)
        assertEquals("a\nb\tc\nd", sanitizeHtml("<table><tr><td><p>a</p><p>b</p></td><td><p>c</p><p>d</p></td></tr></table>").text)
        assertEquals("a\tb\nc\td", sanitizeHtml("<table><tr><td><p>a</p></td><td><p>b</p></td></tr><tr><td><p>c</p></td><td><p>d</p></td></tr></table>").text)
        assertEquals("a\tb\n\td", sanitizeHtml("<table><tr><td><p>a</p></td><td><p>b</p></td></tr><tr><td><p></p></td><td><p>d</p></td></tr></table>").text)
        assertEquals("a\t\nb", sanitizeHtml("<table><tr><td>a</td><td><br>b</td></tr></table>").text)
        assertEquals("a\t\nb", sanitizeHtml("<pre>a\t</pre><p>b</p>").text)

        val cr = sanitizeHtml("a&#13;b")
        assertEquals("a\rb", cr.html)
        assertEquals("a b", cr.text)
        assertEquals("a b", sanitizeHtml("a&#13;&#13;b").text)
        assertEquals("<b>x</b>", sanitizeHtml("&#13;<b>x</b>").html)
        assertEquals("x", sanitizeHtml("&#13;<b>x</b>").text)
        assertEquals("a", sanitizeHtml("&#13;a").html)
        assertEquals("a", sanitizeHtml("&#13;a").text)
        assertEquals("x", sanitizeHtml("<body>x</body>&#13;").html)
        assertEquals("<b>x</b>", sanitizeHtml("<head>&#13;</head><b>x</b>").html)
        val preCr = sanitizeHtml("<pre>a&#13;b</pre>")
        assertEquals("<pre>a\rb</pre>", preCr.html)
        assertEquals("a\rb", preCr.text)
    }

    @Test fun onlyNotLessThanAndNotGreaterThanDecomposeToAForbiddenDomainCodePoint() {
        // The host check refuses U+226E and U+226F by name in place of normalizing the host to NFD. This holds that
        // they are the only code points whose decomposition holds a forbidden domain code point they do not hold
        // themselves, for the JVM's Unicode under Robolectric (a device's may be newer).
        fun forbidden(c: Char) = c < ' ' || c == '\u007f' || c in " #%/:<>?@[\\]^|"
        val found = (0..0x10FFFF).filter { cp ->
            if (cp in 0xD800..0xDFFF) return@filter false
            val s = String(Character.toChars(cp))
            !s.any(::forbidden) && java.text.Normalizer.normalize(s, java.text.Normalizer.Form.NFD).any(::forbidden)
        }
        assertEquals(listOf(0x226E, 0x226F), found)
        for (href in listOf("http://a\u226eb/", "http://\u226f/", "http://a%E2%89%AEb/")) {
            assertEquals(href, "<a>x</a>", sanitizeHtml("<a href=\"$href\">x</a>").html)
        }
    }

    @Test fun percentInHttpHostIsDropped() {
        for (href in listOf("http://exam%ple.com", "http://exam%25ple.com", "http://100%25.example/", "http://exam\uff05ple.com")) {
            assertEquals(href, "<a>x</a>", sanitizeHtml("<a href=\"$href\">x</a>").html)
        }
        assertEquals("<a href=\"mailto://exam%25ple.com\">x</a>", sanitizeHtml("<a href=\"mailto://exam%25ple.com\">x</a>").html)
    }

    /** `ipv6-hosts.mjs`'s generator, here again so the authorities are made, not read: parts a to d, deduplicated and
     * sorted. The test holds the count and digest of each part to the file's, so the two cannot drift. */
    private object Ipv6Sample {
        val pieces = listOf("", "0", "1", "ffff", "FFFF", "10000", "g", "1.2.3.4", "01.2.3.4", "0x1.2.3.4", "256.1.1.1", "1.2.3", "1.2.3.4.5")
        val separators = listOf(":", "::", ":::")
        val ends = listOf("") + separators
        val suffixes = listOf(":0", ":65535", ":65536", "%25x")

        fun tuples(alphabet: List<String>, n: Int): Sequence<List<String>> = sequence {
            if (n == 0) { yield(emptyList()); return@sequence }
            val at = IntArray(n)
            while (true) {
                yield(at.map { alphabet[it] })
                var k = n - 1
                while (k >= 0) { at[k]++; if (at[k] == alphabet.size) { at[k] = 0; k-- } else break }
                if (k < 0) return@sequence
            }
        }

        fun join(lead: String, pieces: List<String>, seps: List<String>, trail: String) =
            lead + pieces.indices.joinToString("") { pieces[it] + (seps.getOrNull(it) ?: "") } + trail

        /** mulberry32, as the script draws it. */
        class Random(seed: Int) {
            private var a = seed
            fun next(): Double {
                a += 0x6d2b79f5
                var t = (a xor (a ushr 15)) * (1 or a)
                t = (t + (t xor (t ushr 7)) * (61 or t)) xor t
                return ((t xor (t ushr 14)).toLong() and 0xffffffffL).toDouble() / 4294967296.0
            }
        }

        fun parts(seed: Int, sample: Int): Map<String, List<String>> {
            val a = linkedSetOf<String>(); val b = linkedSetOf<String>(); val c = linkedSetOf<String>(); val d = linkedSetOf<String>()
            for (n in 1..3) for (lead in ends) for (trail in ends) for (p in tuples(pieces, n)) for (s in tuples(separators, n - 1)) a += "[${join(lead, p, s, trail)}]"
            for (n in 4..9) for (last in listOf("1", "1.2.3.4")) for (lead in ends) for (trail in ends) for (s in tuples(separators, n - 1)) {
                val host = join(lead, List(n - 1) { "1" } + last, s, trail)
                b += "[$host]"
                if (n <= 6) for (suffix in suffixes) d += if (suffix.startsWith("%")) "[$host$suffix]" else "[$host]$suffix"
            }
            val random = Random(seed)
            fun <T> pick(list: List<T>) = list[(random.next() * list.size).toInt()]
            repeat(sample) {
                val n = 4 + (random.next() * 6).toInt()
                val lead = pick(ends); val trail = pick(ends)
                val p = mutableListOf<String>(); val s = mutableListOf<String>()
                for (k in 0 until n) { p += pick(pieces); if (k < n - 1) s += pick(separators) }
                c += "[${join(lead, p, s, trail)}]"
            }
            return mapOf("a" to a.sorted(), "b" to b.sorted(), "c" to c.sorted(), "d" to d.sorted())
        }

        fun digest(list: List<String>) = java.security.MessageDigest.getInstance("SHA-256")
            .digest(list.joinToString("\n").toByteArray()).joinToString("") { "%02x".format(it) }
    }

    @Test fun ipv6HostsAgainstTheWeb() {
        // A bounded sample of the IPv6 grammar (ipv6-hosts.mjs), not a proof: Android keeps no link that Chromium's web
        // host or Node's `new URL` drops, and every link Chromium keeps and Android drops is one Node drops too (the
        // class LLP 1133.006 D1 declares: Chromium keeps against WHATWG, Android must not follow it).
        val file = JSONObject(File("../../../packages/clipboard/test/ipv6-hosts.json").readText())
        val generator = file.getJSONObject("generator")
        val parts = Ipv6Sample.parts(generator.getInt("seed"), generator.getInt("sample"))
        val violations = mutableListOf<String>()
        var chromiumOnly = 0
        for ((name, list) in parts) {
            val part = file.getJSONObject("parts").getJSONObject(name)
            assertEquals("part $name count", part.getInt("count"), list.size)
            assertEquals("part $name digest", part.getString("sha256"), Ipv6Sample.digest(list))
            fun keeps(engine: String, scheme: String): (String) -> Boolean {
                val listed = part.getJSONObject(engine).getJSONObject(scheme)
                val kept = listed.optJSONArray("kept")?.let { a -> (0 until a.length()).map(a::getString).toSet() }
                val dropped = listed.optJSONArray("dropped")?.let { a -> (0 until a.length()).map(a::getString).toSet() }
                return { authority -> kept?.contains(authority) ?: !dropped!!.contains(authority) }
            }
            for (scheme in listOf("http", "mailto")) {
                val chromium = keeps("chromium", scheme); val node = keeps("node", scheme)
                for (authority in list) {
                    val href = "$scheme://$authority/"
                    val android = sanitizeHtml("<a href=\"$href\">x</a>").html != "<a>x</a>"
                    if (android && (!chromium(authority) || !node(authority))) violations += href
                    if (!android && chromium(authority)) {
                        chromiumOnly++
                        if (node(authority)) violations += "dropped though Node keeps it: $href"
                    }
                }
            }
        }
        assertTrue(violations.take(20).joinToString("\n"), violations.isEmpty())
        assertEquals("links Chromium keeps and Android and Node drop", IPV6_CHROMIUM_ONLY, chromiumOnly)
    }

    @Test fun whatItWritesReadsBackUnchangedWithOnlyTheAllowlist() {
        for (i in 0 until vectors.length()) {
            val v = vectors.getJSONObject(i)
            val first = android(v.getString("input"))
            if (first.has("refused")) continue
            val html = first.getString("html")
            assertEquals(v.getString("name"), html, sanitizeHtml(html).html)
            val tags = Regex("</?([a-z0-9]+)").findAll(html).map { it.groupValues[1] }.toSet()
            assertTrue("${v.getString("name")}: $tags", allowed.containsAll(tags))
        }
    }
}
