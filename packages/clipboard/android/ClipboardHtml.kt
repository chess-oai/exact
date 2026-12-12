package exact.clipboard

// text/html written on Android (LLP 1133.006 D1, expo/exact#1588): a strict tokenizer, since the platform has no HTML
// parser a package can call. The output is built only from the names Apple and the web keep and from escaped text,
// never from input substrings, so markup the tokenizer misreads cannot pass the allowlist.
//
// - Kept: Apple's and the web's `formatting` elements, with an anchor's absolute http(s) or mailto `href` (checked after
//   its character references are decoded); the `containers`' children. Dropped with their contents: a `hidden`
//   element, comments, `script`, `style` and the other raw-text elements, and every other element.
// - It reads the tree a browser builds only where the two agree: explicit end tags nested correctly, with the trivial
//   implied closes of `p`, `li`, `dd` and `dt`. What would need the browser's tree repair (a misnested end tag, foster
//   parenting in a table, an element a browser reopens) and what it does not model (CDATA, processing instructions,
//   `svg` and `math`, `noscript`, a character reference it has no table entry for) refuses NotAllowedError, as the
//   Clipboard API rejects a sanitization that fails.
// - The plain text is derived in the same walk, for an item that gives none: blocks on lines of their own, cells
//   separated by tabs, runs of white space as one space outside `pre`.

internal class HtmlRefusal(message: String) : Exception(message)

/** The sanitized markup and the plain text read from it. */
internal class Sanitized(val html: String, val text: String)

private val FORMATTING = ("a b blockquote br caption code dd del div dl dt em h1 h2 h3 h4 h5 h6 hr i ins kbd li mark ol p pre s " +
    "small span strong sub sup table tbody td th thead tfoot tr u ul").split(" ").toSet()
private val CONTAINERS = setOf("html", "body", "main", "section", "article", "header", "footer")
/** Elements a browser parses with no contents. */
private val VOID = setOf("area", "base", "basefont", "bgsound", "br", "embed", "hr", "img", "input", "link", "meta", "source",
    "track", "wbr", "param")
/** Elements whose contents are text up to their end tag, which no host keeps. */
private val RAW = setOf("script", "style", "title", "textarea", "xmp", "iframe", "noembed", "noframes")
/** What may stand in `head`. */
private val HEAD = setOf("meta", "link", "base", "basefont", "bgsound", "title", "noframes", "style", "script")
/** What the tokenizer does not model: `noscript` (parsed as markup or as text, as scripting is off or on), text with no
 * end, foreign content, and elements whose parsing reopens, moves or merges others. */
private val REFUSED = setOf("noscript", "plaintext", "listing",
    "svg", "math", "template", "select", "option", "optgroup", "datalist", "button", "form", "frameset", "frame", "image",
    "isindex", "applet", "object", "marquee", "keygen", "col", "colgroup", "nobr", "menuitem", "rb", "rp", "rt", "rtc")
/** Start tags that close an open `p` (HTML's "in body" rules, `table` as in no-quirks mode). */
private val CLOSES_P = ("address article aside blockquote center details dialog dir div dl fieldset figcaption figure footer " +
    "header hgroup main menu nav ol p search section summary ul h1 h2 h3 h4 h5 h6 pre li dd dt hr table xmp").split(" ").toSet()
/** End tags HTML closes after generating implied end tags; any other end tag must close the current element itself. */
private val BLOCK_END = (CLOSES_P - setOf("hr", "table", "p", "li", "dd", "dt")) + setOf("p", "li", "dd", "dt", "body", "html", "td", "th")
private val IMPLIED = setOf("p", "li", "dd", "dt")
private val HEADINGS = setOf("h1", "h2", "h3", "h4", "h5", "h6")
/** HTML's special elements that stop the search for an open `li`, `dd` or `dt` (the others are `address`, `div`, `p`). */
private val SPECIAL = ("applet area article aside base basefont bgsound blockquote body br button caption center col colgroup dd " +
    "details dir dl dt embed fieldset figcaption figure footer form frame frameset h1 h2 h3 h4 h5 h6 head header hgroup hr html " +
    "iframe img input keygen li link listing main marquee menu meta nav noembed noframes noscript object ol param plaintext pre " +
    "script search section select source style summary table tbody td template textarea tfoot th thead title tr track ul wbr xmp")
    .split(" ").toSet()
private val TABLE_SCOPE = setOf("html", "table", "td", "th", "caption")
/** Where each table part may start, by the element it must be opened in. */
private val TABLE_PARENT = mapOf("caption" to setOf("table"), "tbody" to setOf("table"), "thead" to setOf("table"),
    "tfoot" to setOf("table"), "tr" to setOf("table", "tbody", "thead", "tfoot"), "td" to setOf("tr"), "th" to setOf("tr"))
private val TABLE_ROWS = setOf("table", "tbody", "thead", "tfoot", "tr")
/** Lines of their own in the derived text. */
private val LINES = setOf("blockquote", "caption", "dd", "div", "dl", "dt", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "li", "ol",
    "p", "pre", "table", "tr", "ul") + CONTAINERS
private const val MOST_DEPTH = 256
/** ASCII HTML whitespace, including `\r` which character references (`&#13;`) decode after source normalization. */
private const val HTML_SPACE = " \t\n\u000c\r"

/** Character references with no `;` that HTML still decodes (its legacy names), and their characters. */
private val LEGACY: Map<String, Int> = run {
    val latin = ("nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 sup3 acute " +
        "micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest Agrave Aacute Acirc Atilde Auml Aring AElig " +
        "Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash " +
        "Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc " +
        "euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml " +
        "yacute thorn yuml").split(" ")
    latin.withIndex().associate { (i, name) -> name to 0xA0 + i } +
        mapOf("amp" to '&'.code, "AMP" to '&'.code, "lt" to '<'.code, "LT" to '<'.code, "gt" to '>'.code, "GT" to '>'.code,
            "quot" to '"'.code, "QUOT" to '"'.code, "COPY" to 0xA9, "REG" to 0xAE)
}

/** Named references decoded only with their `;`: the legacy names, `apos` and HTML 4's common punctuation. Any other
 * named reference refuses, since HTML's table may name it. */
private val NAMED: Map<String, Int> = LEGACY + mapOf("apos" to 0x27, "ensp" to 0x2002, "emsp" to 0x2003, "thinsp" to 0x2009,
    "zwnj" to 0x200C, "zwj" to 0x200D, "lrm" to 0x200E, "rlm" to 0x200F, "ndash" to 0x2013, "mdash" to 0x2014,
    "lsquo" to 0x2018, "rsquo" to 0x2019, "sbquo" to 0x201A, "ldquo" to 0x201C, "rdquo" to 0x201D, "bdquo" to 0x201E,
    "dagger" to 0x2020, "Dagger" to 0x2021, "bull" to 0x2022, "hellip" to 0x2026, "permil" to 0x2030, "prime" to 0x2032,
    "Prime" to 0x2033, "lsaquo" to 0x2039, "rsaquo" to 0x203A, "oline" to 0x203E, "frasl" to 0x2044, "euro" to 0x20AC,
    "trade" to 0x2122, "OElig" to 0x152, "oelig" to 0x153, "Scaron" to 0x160, "scaron" to 0x161, "Yuml" to 0x178,
    "fnof" to 0x192, "circ" to 0x2C6, "tilde" to 0x2DC)
private val LONGEST_LEGACY = LEGACY.keys.maxOf { it.length }

/** [input] sanitized (module comment), or [HtmlRefusal] where it cannot be read as a browser would. */
internal fun sanitizeHtml(input: String, check: () -> Unit = {}): Sanitized =
    HtmlReader(input.replace("\r\n", "\n").replace('\r', '\n'), check).read()

private class Open(
    val name: String,
    val emitted: Boolean,
    val dropping: Boolean,
    val cellStart: Int = -1,
    val priorLine: Boolean = false,
    val priorCell: Open? = null,
) { var cells = 0 }

private class HtmlReader(private val s: String, private val check: () -> Unit) {
    private var at = 0
    private val stack = ArrayList<Open>()
    private val html = StringBuilder()
    private val text = StringBuilder()
    private var space = false
    /** The innermost open non-dropped `td`/`th`, so block breaks resolve inside each cell rather than around `\t`. */
    private var cell: Open? = null
    /** Where the document is: 0 before anything, 1 in an explicit `head`, 2 after it, 3 in the body, 4 after the body. */
    private var phase = 0
    /** Whether `<html>` (explicit or implied by a head element) has opened. */
    private var hasHtml = false
    /** Whether `<head>` (explicit or implied by a head element) has opened. */
    private var hasHead = false
    private var skipNewline = false

    private fun refuse(why: String): Nothing = throw HtmlRefusal(why)
    private val dropping get() = stack.lastOrNull()?.dropping == true
    private val current get() = stack.lastOrNull()?.name

    fun read(): Sanitized {
        if ('\u0000' in s) refuse("NUL")
        while (at < s.length) {
            // A cancelled write stops here, so the next one need not wait for this one's input.
            check()
            val lt = s.indexOf('<', at).let { if (it < 0) s.length else it }
            if (lt > at) characters(decode(s.substring(at, lt), attribute = false))
            at = lt
            if (at < s.length) markup()
        }
        while (stack.isNotEmpty()) pop()
        // A block's closing line break waits for what follows it, so none ends the text; `pre` keeps its own.
        return Sanitized(html.toString(), text.toString())
    }

    private fun markup() {
        // Only a line feed straight after <pre> is dropped.
        skipNewline = false
        val next = s.getOrNull(at + 1)
        when {
            s.startsWith("<!--", at) -> comment()
            next == '!' && asciiAt(at + 2, "doctype") -> {
                if (phase != 0 || hasHtml || hasHead) refuse("a doctype after the document starts")
                // A doctype ends at its first `>`, even inside a quoted identifier.
                at = s.indexOf('>', at).takeIf { it >= 0 }?.plus(1) ?: refuse("an unterminated doctype")
            }
            next == '!' || next == '?' -> refuse("CDATA, a processing instruction or a bogus comment")
            next == '/' -> endTag()
            next != null && next.isAsciiLetter() -> startTag()
            else -> { characters("<"); at++ }
        }
    }

    private fun comment() {
        val body = at + 4
        if (s.startsWith(">", body) || s.startsWith("->", body)) refuse("an abruptly closed comment")
        val end = s.indexOf("-->", body).takeIf { it >= 0 } ?: refuse("an unterminated comment")
        if (s.subSequence(body, end).contains("--!>")) refuse("a comment closed by --!>")
        at = end + 3
    }

    private class Tag(val name: String, val attributes: Map<String, String>)

    private fun tag(end: Boolean): Tag {
        var i = at + (if (end) 2 else 1)
        val start = i
        while (i < s.length && s[i] !in " \t\n\u000c/>") i++
        val name = s.substring(start, i).asciiLower()
        val attributes = LinkedHashMap<String, String>()
        while (true) {
            while (i < s.length && s[i] in " \t\n\u000c/") i++
            if (i >= s.length) refuse("an unterminated tag")
            if (s[i] == '>') { at = i + 1; return Tag(name, attributes) }
            val a = i
            i++
            while (i < s.length && s[i] !in " \t\n\u000c/>=") i++
            val key = s.substring(a, i).asciiLower()
            while (i < s.length && s[i] in " \t\n\u000c") i++
            var value = ""
            if (i < s.length && s[i] == '=') {
                i++
                while (i < s.length && s[i] in " \t\n\u000c") i++
                if (i >= s.length) refuse("an unterminated tag")
                val quote = s[i]
                if (quote == '"' || quote == '\'') {
                    val close = s.indexOf(quote, i + 1).takeIf { it >= 0 } ?: refuse("an unterminated attribute")
                    value = s.substring(i + 1, close)
                    i = close + 1
                } else {
                    val v = i
                    while (i < s.length && s[i] !in " \t\n\u000c>") i++
                    value = s.substring(v, i)
                }
            }
            // A browser keeps an attribute's first value.
            if (key !in attributes) attributes[key] = value
        }
    }

    private fun startTag() {
        val tag = tag(end = false)
        val name = tag.name
        if (name in REFUSED) refuse("<$name>")
        when (name) {
            "html" -> {
                if (phase != 0 || hasHtml || hasHead) refuse("<html> after the document starts")
                hasHtml = true
                open(tag)
                return
            }
            "head" -> {
                if (phase != 0 || hasHead || stack.any { it.name != "html" }) refuse("<head> after the document starts")
                hasHtml = true
                hasHead = true
                phase = 1
                open(tag)
                return
            }
            "body" -> {
                if (phase > 2 || stack.any { it.name != "html" }) refuse("<body> after the body starts")
                hasHtml = true
                phase = 3
                open(tag)
                return
            }
        }
        val raw = name in RAW
        if (phase == 1) {
            if (name !in HEAD) refuse("<$name> in <head>")
        } else if (name !in HEAD) body()
        else if (phase == 0) { hasHtml = true; hasHead = true }
        if (phase == 4) refuse("<$name> after the body")
        tableContext(name)
        // Without a doctype a browser parses in quirks mode, where a table opens inside the paragraph.
        if (name == "table" && pInScope() >= 0) refuse("<table> inside <p>")
        if (name in CLOSES_P) closeP()
        when (name) {
            "li" -> closeItem(setOf("li"))
            "dd", "dt" -> closeItem(setOf("dd", "dt"))
            in HEADINGS -> if (current in HEADINGS) refuse("a heading inside a heading")
            "a" -> if (stack.any { it.name == "a" }) refuse("a link inside a link")
        }
        if (raw) return rawText(tag)
        open(tag)
        if (name in VOID) pop()
        if (name == "pre") skipNewline = true
    }

    /** Text or an element that starts the body, which a browser opens for it where none was written. */
    private fun body() {
        if (phase == 1) refuse("body content inside <head>")
        if (phase == 0 || phase == 2) phase = 3
    }

    /** Table parts open only in the part that holds them, and nothing else opens directly in a table or a row. */
    private fun tableContext(name: String) {
        val parents = TABLE_PARENT[name]
        if (parents != null) { if (current !in parents) refuse("<$name> outside its table part"); return }
        if (current in TABLE_ROWS && name != "script" && name != "style") refuse("<$name> directly in <$current>")
    }

    /** Where the `p` in button scope is on the stack, or -1. */
    private fun pInScope(): Int {
        for (i in stack.indices.reversed()) {
            if (stack[i].name == "p") return i
            if (stack[i].name in TABLE_SCOPE) return -1
        }
        return -1
    }

    private fun closeP() {
        val p = pInScope()
        if (p < 0) return
        if (p == stack.lastIndex) pop() else refuse("a block inside an element inside <p>")
    }

    /** An `li` closes an open `li`, a `dd` or `dt` either of them, as HTML does, where only a `p` lies between. */
    private fun closeItem(items: Set<String>) {
        for (i in stack.indices.reversed()) {
            val name = stack[i].name
            if (name in items) {
                if ((i + 1..stack.lastIndex).any { stack[it].name != "p" }) refuse("a list item reopened across other elements")
                while (stack.size > i) pop()
                return
            }
            if (name in SPECIAL && name !in setOf("address", "div", "p")) return
        }
    }

    private fun open(tag: Tag) {
        val name = tag.name
        if (stack.size >= MOST_DEPTH) refuse("more than $MOST_DEPTH elements deep")
        val dropped = dropping || "hidden" in tag.attributes || (name !in FORMATTING && name !in CONTAINERS)
        val emitted = !dropped && name in FORMATTING
        var cellStart = -1
        var priorLine = false
        val priorCell = cell
        if (!dropped) {
            if (name in LINES) line()
            if (name == "td" || name == "th") {
                if (stack.last().cells++ > 0) { put('\t'); space = false }
                cellStart = text.length
                priorLine = line
            }
            if (name == "br") { put('\n'); space = false }
        }
        if (emitted) {
            html.append('<').append(name)
            if (name == "a") tag.attributes["href"]?.let { decode(it, attribute = true) }?.takeIf(::linkable)
                ?.let { html.append(" href=\"").append(escape(it, attribute = true)).append('"') }
            html.append('>')
        }
        val opened = Open(name, emitted, dropped, cellStart, priorLine, priorCell)
        if (!dropped && (name == "td" || name == "th")) cell = opened
        stack.add(opened)
    }

    private fun pop() {
        val open = stack.removeAt(stack.lastIndex)
        if (open.emitted && open.name !in VOID) html.append("</").append(open.name).append('>')
        if (!open.dropping) {
            if (open.name == "td" || open.name == "th") {
                // Keep a pre-cell row break only if this cell stayed empty; discard intra-cell block breaks.
                line = if (text.length == open.cellStart) open.priorLine else false
                space = false
                cell = open.priorCell
            } else if (open.name in LINES) line()
        }
    }

    private fun endTag() {
        val tag = tag(end = true)
        val name = tag.name
        when {
            name == "head" -> { if (phase != 1 || current != "head") refuse("</head> outside <head>"); pop(); phase = 2 }
            name == "body" || name == "html" -> {
                // After the body only white space may follow; what is still open closes as at the end.
                if (phase == 1) refuse("</$name> inside <head>")
                while (stack.isNotEmpty() && (name == "html" || stack.any { it.name == "body" })) pop()
                phase = 4
            }
            name in VOID || name == "br" -> refuse("</$name>")
            else -> {
                if (name in BLOCK_END) while (current in IMPLIED && current != name) pop()
                if (current != name) refuse("</$name> does not close the current element")
                pop()
            }
        }
    }

    private fun rawText(tag: Tag) {
        val name = tag.name
        var i = at
        while (true) {
            val close = s.indexOf("</", i).takeIf { it >= 0 } ?: refuse("an unterminated <$name>")
            // HTML folds only ASCII case: `</ſcript>` is no end tag, though Unicode folds ſ to s.
            if (asciiAt(close + 2, name) && s.getOrNull(close + 2 + name.length)?.let { it in " \t\n\u000c/>" } == true) {
                if (name == "script" && s.subSequence(at, close).contains("<!--")) refuse("<!-- inside <script>")
                at = close
                tag(end = true)
                return
            }
            i = close + 2
        }
    }

    private fun characters(value: String) {
        var chars = value
        if (skipNewline) { skipNewline = false; if (chars.startsWith("\n")) chars = chars.substring(1) }
        if (chars.isEmpty()) return
        val blank = chars.all { it in HTML_SPACE }
        if (!blank) {
            if (phase == 4) refuse("text after the body")
            // Before `html` or in an implied `head` a browser ignores white space, and after `</head>` puts it outside the
            // body; written here, it would read back as the first; the body starts at the first other character.
            if (phase == 0 || phase == 2) chars = chars.trimStart { it in HTML_SPACE }
            body()
            if (current in TABLE_ROWS) refuse("text directly in <$current>")
        } else if (phase != 3 || dropping) return
        if (dropping) return
        val pre = stack.any { it.name == "pre" }
        val clean = chars.replaceLoneSurrogates()
        // `innerHTML` writes the newline after <pre> twice when the text starts with one, so a reader keeps it.
        if (current == "pre" && html.endsWith("<pre>") && clean.startsWith("\n")) html.append('\n')
        html.append(escape(clean, attribute = false))
        for (c in clean) {
            if (pre) { put(c); continue }
            if (c in HTML_SPACE) { space = true; continue }
            if (space && !line && text.isNotEmpty() && text.last() !in "\n\t") put(' ')
            space = false
            put(c)
        }
    }

    /** A line break owed to a block's start or end, written before the next character. */
    private var line = false

    private fun put(c: Char) {
        if (line && text.isNotEmpty() && text.last() != '\n') text.append('\n')
        line = false
        text.append(c)
    }

    /** A line break in the derived text before what follows, unless one is already there or at the start of a cell. */
    private fun line() {
        if (cell == null || text.length > cell!!.cellStart) line = true
        space = false
    }

    /** Whether [name], lower-case ASCII, is at [i], ASCII case folded as HTML folds tag names. */
    private fun asciiAt(i: Int, name: String) =
        i + name.length <= s.length && name.indices.all { s[i + it].asciiLowerChar() == name[it] }

    /** [value] with its character references decoded as HTML decodes them, or [HtmlRefusal] for a name the tables
     * here may not decode as HTML's would. */
    private fun decode(value: String, attribute: Boolean): String {
        if ('&' !in value) return value
        val out = StringBuilder(value.length)
        var i = 0
        while (i < value.length) {
            val c = value[i]
            if (c != '&') { out.append(c); i++; continue }
            if (value.getOrNull(i + 1) == '#') { i = numeric(value, i, out); continue }
            var j = i + 1
            while (j < value.length && value[j].isAsciiLetterOrDigit()) j++
            val name = value.substring(i + 1, j)
            if (name.isEmpty()) { out.append('&'); i++; continue }
            if (value.getOrNull(j) == ';') {
                val code = NAMED[name] ?: refuse("the character reference &$name;")
                out.appendCodePoint(code)
                i = j + 1
                continue
            }
            val legacy = (minOf(name.length, LONGEST_LEGACY) downTo 1).map { name.substring(0, it) }.firstOrNull { it in LEGACY }
            val after = value.getOrNull(i + 1 + (legacy?.length ?: 0))
            if (legacy == null || (attribute && (after == '=' || after?.isAsciiLetterOrDigit() == true))) {
                out.append(value, i, j)
            } else {
                out.appendCodePoint(LEGACY.getValue(legacy))
                out.append(name, legacy.length, name.length)
            }
            i = j
        }
        return out.toString()
    }

    private fun numeric(value: String, start: Int, out: StringBuilder): Int {
        val hex = value.getOrNull(start + 2)?.let { it == 'x' || it == 'X' } == true
        var j = start + if (hex) 3 else 2
        val digits = j
        var code = 0L
        while (j < value.length && (if (hex) value[j].isHexDigit() else value[j].isAsciiDigit())) {
            code = minOf(code * (if (hex) 16 else 10) + Character.digit(value[j], 16), 0x110000L)
            j++
        }
        // With no digits HTML writes the reference as text. Chromium's DOMParser reads `&#x;` as U+FFFD, its HTML parser
        // as text, so that one is not modelled; `&#x` before anything else, and `&#;`, are text in both.
        if (j == digits) {
            if (hex && value.getOrNull(j) == ';') refuse("a hexadecimal reference with no digits")
            out.append(value, start, j)
            return j
        }
        if (value.getOrNull(j) == ';') j++
        if (code in 0x80..0x9F) refuse("a numeric reference to a C1 control")
        out.appendCodePoint(if (code == 0L || code > 0x10FFFF || code in 0xD800..0xDFFF) 0xFFFD else code.toInt())
        return j
    }
}

/**
 * Whether an anchor keeps [href], by the web host's rule: it starts `http://`, `https://` or `mailto:`, and the WHATWG
 * URL parser (`new URL`) accepts it, with a host for http(s). The parse here is WHATWG's for what decides that: trailing
 * C0 controls and spaces trimmed and tabs and newlines removed; for http(s) extra slashes and backslashes skipped, the
 * authority up to `/`, `\`, `?` or `#`, userinfo up to its last `@`, a port of at most 65535, IPv6 without a zone, and
 * a percent-decoded host turned to ASCII by UTS 46 as WHATWG's domain-to-ASCII does ([asciiDomain]), then checked
 * as a domain and, where its last label is a number, as an IPv4 address. A `mailto://` authority is an opaque host,
 * checked as WHATWG checks one ([opaqueAuthority]).
 */
private fun linkable(href: String): Boolean {
    val start = href.take(8).asciiLower()
    val http = start.startsWith("http://") || start.startsWith("https://")
    if (!http && !start.startsWith("mailto:")) return false
    val url = href.trimEnd { it <= ' ' }.filterNot { it == '\t' || it == '\n' || it == '\r' }
    val rest = url.substring(url.indexOf(':') + 1)
    if (!http) return !rest.startsWith("//") || opaqueAuthority(rest.substring(2).takeWhile { it !in "/?#" })
    val authority = rest.trimStart('/', '\\').takeWhile { it !in "/\\?#" }
    val at = authority.lastIndexOf('@')
    val hostPort = authority.substring(at + 1)
    return hostPort.isNotEmpty() && whatwgHost(hostPort)
}

/** Whether [authority] (`host[:port]`, no userinfo) is a host and port WHATWG's parser accepts for a special URL. */
private fun whatwgHost(authority: String): Boolean {
    val bracket = authority.startsWith("[")
    val close = if (bracket) authority.indexOf(']').takeIf { it > 0 } ?: return false else -1
    val host = if (bracket) authority.substring(1, close) else authority.substringBefore(':')
    val port = authority.substring(if (bracket) close + 1 else host.length)
    if (!bracket && host.isEmpty()) return false
    if (port.isNotEmpty() && !port(port)) return false
    if (bracket) return ipv6(host)
    val decoded = percentDecoded(host)
    // Bounded before ICU, whose UTS 46 is super-linear in a long label or many marks. The bound, a DNS name's 253
    // characters, is Android's own: Chromium and WebKit keep longer hosts, so Android refuses more than the web here.
    // Also in its decomposition: UTS 46 composes `<` or `>` with U+0338 into U+226E or U+226F, which the web refuses.
    // A run of more than 30 combining marks (general category M, as spelled; the number is UAX #15's stream-safe
    // bound) is refused before any normalization, whose canonical reordering is quadratic in a run.
    if (decoded.length > MOST_HOST || decoded.any(::forbiddenInDomain) || markRun(decoded) > MOST_MARKS) return false
    val ascii = asciiDomain(decoded) ?: return false
    return ascii.length <= MOST_HOST && domain(ascii)
}

/** The longest run of combining marks (general category M) a host may hold, the number of UAX #15's stream-safe bound. */
private const val MOST_MARKS = 30

/** The longest run of combining marks in [s]. */
private fun markRun(s: String): Int {
    var longest = 0
    var run = 0
    var i = 0
    while (i < s.length) {
        val c = s.codePointAt(i)
        val type = Character.getType(c)
        run = if (type == Character.NON_SPACING_MARK.toInt() || type == Character.COMBINING_SPACING_MARK.toInt() ||
            type == Character.ENCLOSING_MARK.toInt()) run + 1 else 0
        longest = maxOf(longest, run)
        i += Character.charCount(c)
    }
    return longest
}

/** The longest host kept: DNS's 253 characters, checked before and after UTS 46. */
private const val MOST_HOST = 253

/** WHATWG's forbidden domain code points, plus U+226E (`≮`) and U+226F (`≯`), the only Unicode code points whose NFD
 * decomposition contains one (`<` or `>` with U+0338, which UTS 46 composes back). */
private fun forbiddenInDomain(c: Char) = c < ' ' || c == '\u007f' || c in FORBIDDEN_DOMAIN || c == '\u226e' || c == '\u226f'

/** WHATWG's forbidden host code points, which an opaque host may not hold. */
private const val FORBIDDEN_HOST = "\u0000\t\n\r #/:<>?@[\\]^|"

/** Whether a non-special URL's [authority] (`mailto://…`) is one WHATWG accepts: userinfo up to its last `@`, then an
 * opaque host, possibly empty but not after `@` or before a port, of no forbidden host code point, and a port of at
 * most 65535. */
private fun opaqueAuthority(authority: String): Boolean {
    val at = authority.lastIndexOf('@')
    val hostPort = authority.substring(at + 1)
    if (at >= 0 && hostPort.isEmpty()) return false
    if (hostPort.startsWith("[")) return whatwgHostPort(hostPort, ::ipv6)
    val colon = hostPort.indexOf(':')
    val host = if (colon < 0) hostPort else hostPort.substring(0, colon)
    if (colon >= 0 && host.isEmpty()) return false
    // Chromium and WebKit refuse a non-ASCII opaque host, which WHATWG would percent-encode; so does Android.
    if (host.any { it in FORBIDDEN_HOST || it.code >= 0x80 }) return false
    return colon < 0 || port(hostPort.substring(colon))
}

private fun whatwgHostPort(authority: String, address: (String) -> Boolean): Boolean {
    val close = authority.indexOf(']').takeIf { it > 0 } ?: return false
    return address(authority.substring(1, close)) && authority.substring(close + 1).let { it.isEmpty() || port(it) }
}

/** Whether [port], `:` and digits, is one WHATWG accepts: at most 65535, empty allowed. */
private fun port(port: String): Boolean {
    if (port[0] != ':' || !port.substring(1).all { it in '0'..'9' }) return false
    val digits = port.substring(1).trimStart('0')
    return digits.length <= 5 && (digits.isEmpty() || digits.toInt() <= 65535)
}

/** UTS 46 as WHATWG's domain-to-ASCII sets it (non-transitional, CheckBidi and CheckJoiners, no STD3 rules), and the
 * errors its settings leave unchecked (CheckHyphens and VerifyDnsLength are false); null where ICU is missing. */
private val uts46: Pair<android.icu.text.IDNA, Set<android.icu.text.IDNA.Error>>? = try {
    android.icu.text.IDNA.getUTS46Instance(android.icu.text.IDNA.NONTRANSITIONAL_TO_ASCII or
        android.icu.text.IDNA.NONTRANSITIONAL_TO_UNICODE or android.icu.text.IDNA.CHECK_BIDI or android.icu.text.IDNA.CHECK_CONTEXTJ) to
        setOf(android.icu.text.IDNA.Error.LEADING_HYPHEN, android.icu.text.IDNA.Error.TRAILING_HYPHEN,
            android.icu.text.IDNA.Error.HYPHEN_3_4, android.icu.text.IDNA.Error.EMPTY_LABEL,
            android.icu.text.IDNA.Error.LABEL_TOO_LONG, android.icu.text.IDNA.Error.DOMAIN_NAME_TOO_LONG)
} catch (_: Throwable) { null }

/** [domain] as WHATWG's domain-to-ASCII gives it, by the device's ICU, or null where it fails, where ICU is missing
 * or throws, or where an `xn--` label of the input or the result is not one ([punycodeLabel]). ICU 63 and 66 (API 29
 * and 30) map a bare `xn--` to an empty label, so the input's labels are checked too, split at the four full stops UTS 46
 * splits at: one whose mapping starts `xn--` must be spelled so in ASCII already, since a device's mapping differs
 * between Unicode versions (U+1E9E maps to `ss` up to Unicode 15.0, to `ß` from 15.1). */
private fun asciiDomain(domain: String): String? {
    fun punycodes(name: String) = name.asciiLower().split('.').all { label -> !label.startsWith("xn--") || punycodeLabel(label) }
    val mapping = uts46Mapping ?: return null
    // A label is Punycode only where the input spells it so in ASCII: what the device's mapping alone turns into an
    // `xn--` label (full-width letters, a letter another Unicode version maps otherwise) is refused, not decoded.
    for (label in domain.split('.', '\u3002', '\uff0e', '\uff61')) {
        val mapped = try { mapping.normalize(label) } catch (_: Throwable) { return null }
        if ('.' in mapped) return null
        if (mapped.startsWith("xn--") && (mapped != label.asciiLower() || !punycodeLabel(mapped))) return null
    }
    val ascii = toAscii(domain) ?: return null
    return ascii.takeIf(::punycodes)
}

/** UTS 46's mapping alone, as ICU applies it before splitting labels; null where ICU lacks it. */
private val uts46Mapping: android.icu.text.Normalizer2? = try {
    android.icu.text.Normalizer2.getInstance(null, "uts46", android.icu.text.Normalizer2.Mode.COMPOSE)
} catch (_: Throwable) { null }

private fun toAscii(domain: String): String? {
    val (idna, ignored) = uts46 ?: return null
    return try {
        val info = android.icu.text.IDNA.Info()
        val out = StringBuilder(domain.length)
        idna.nameToASCII(domain, out, info)
        out.toString().takeIf { info.errors.all { it in ignored } && it.isNotEmpty() }
    } catch (_: Throwable) {
        null
    }
}

/** Whether [label], lower-case `xn--…`, is a Punycode label the web accepts, checked here rather than trusted to the
 * device's ICU (ICU 63 to 75 keep some that ICU 78, Chromium and WebKit refuse): it decodes, to a non-empty label with a
 * non-ASCII code point that does not itself start `xn--`, and ToASCII of that gives [label] back. */
private fun punycodeLabel(label: String): Boolean {
    val decoded = punycodeDecode(label.substring(4)) ?: return false
    if (decoded.isEmpty() || decoded.all { it.code < 0x80 } || decoded.asciiLower().startsWith("xn--")) return false
    return toAscii(decoded) == label
}

/** RFC 3492's Punycode decoding of [input], or null where it is malformed or overflows. */
private fun punycodeDecode(input: String): String? {
    val delimiter = input.lastIndexOf('-')
    // RFC 3492 writes the delimiter only after basic code points; ICU refuses one that leads.
    if (delimiter == 0) return null
    val output = ArrayList<Int>()
    for (i in 0 until maxOf(delimiter, 0)) { if (input[i].code >= 0x80) return null; output.add(input[i].code) }
    var n = 128L
    var i = 0L
    var bias = 72
    var at = if (delimiter >= 0) delimiter + 1 else 0
    while (at < input.length) {
        val old = i
        var w = 1L
        var k = 36
        while (true) {
            if (at >= input.length) return null
            val c = input[at++]
            val digit = when (c) { in 'a'..'z' -> c - 'a'; in 'A'..'Z' -> c - 'A'; in '0'..'9' -> c - '0' + 26; else -> return null }
            i += digit * w
            if (i > Int.MAX_VALUE) return null
            val t = if (k <= bias) 1 else if (k >= bias + 26) 26 else k - bias
            if (digit < t) break
            w *= 36 - t
            if (w > Int.MAX_VALUE) return null
            k += 36
        }
        val size = output.size + 1
        var delta = if (old == 0L) (i - old) / 700 else (i - old) / 2
        delta += delta / size
        var steps = 0
        while (delta > 455) { delta /= 35; steps += 36 }
        bias = (steps + 36 * delta / (delta + 38)).toInt()
        n += i / size
        i %= size
        if (n > 0x10FFFF || n in 0xD800..0xDFFF) return null
        output.add(i.toInt(), n.toInt())
        i++
    }
    return buildString { output.forEach { appendCodePoint(it) } }
}

/** [host] percent-decoded to bytes and read as UTF-8 (a BOM kept, malformed bytes as U+FFFD), as WHATWG reads it. */
private fun percentDecoded(host: String): String {
    if ('%' !in host) return host
    val bytes = java.io.ByteArrayOutputStream(host.length)
    var i = 0
    while (i < host.length) {
        val c = host[i]
        if (c == '%' && i + 2 <= host.lastIndex && host[i + 1].isHexDigit() && host[i + 2].isHexDigit()) {
            bytes.write((Character.digit(host[i + 1], 16) shl 4) or Character.digit(host[i + 2], 16))
            i += 3
        } else {
            val end = if (c.isHighSurrogate() && i + 1 < host.length) i + 2 else i + 1
            bytes.write(host.substring(i, end).toByteArray(Charsets.UTF_8))
            i = end
        }
    }
    return String(bytes.toByteArray(), Charsets.UTF_8)
}

/** An IPv6 address as WHATWG parses one: eight groups of up to four hex digits, one `::`, an IPv4 tail; no zone. */
private fun ipv6(address: String): Boolean {
    if (address.isEmpty() || address.count { it == ':' } < 2) return false
    val halves = address.split("::")
    if (halves.size > 2) return false
    var groups = 0
    for ((h, half) in halves.withIndex()) {
        if (half.isEmpty()) continue
        val parts = half.split(':')
        for ((i, part) in parts.withIndex()) {
            val tail = h == halves.lastIndex && i == parts.lastIndex && '.' in part
            if (tail) {
                val octets = part.split('.')
                if (octets.size != 4 || octets.any { o -> o.isEmpty() || o.length > 3 || !o.all { it in '0'..'9' } ||
                        (o.length > 1 && o[0] == '0') || o.toInt() > 255 }) return false
                groups += 2
            } else {
                if (part.isEmpty() || part.length > 4 || !part.all { it.isHexDigit() }) return false
                groups++
            }
        }
    }
    return if (halves.size == 2) groups <= 7 else groups == 8
}

/** WHATWG's forbidden domain code points, ASCII ones; C0 controls and DEL too. */
private const val FORBIDDEN_DOMAIN = " #%/:<>?@[\\]^|"

/** An ASCII domain from [asciiDomain] that WHATWG accepts: none of its forbidden code points, and where its last
 * label is a number, an IPv4 address by WHATWG's rules. */
private fun domain(host: String): Boolean {
    if (host.any { it < ' ' || it == '\u007f' || it in FORBIDDEN_DOMAIN }) return false
    val parts = host.asciiLower().split('.')
    val labels = if (parts.size > 1 && parts.last().isEmpty()) parts.dropLast(1) else parts
    val last = labels.last()
    val numeric = last.isNotEmpty() && (last.all { it in '0'..'9' } || ipv4Number(last) != null)
    if (!numeric) return true
    if (labels.size > 4) return false
    val numbers = labels.map { ipv4Number(it) ?: return false }
    if (numbers.dropLast(1).any { it > 255 }) return false
    return numbers.last() < 1L shl (8 * (5 - numbers.size))
}

/** One part of a WHATWG IPv4 address (`0x` hex, a leading `0` octal, else decimal), or null where it is none. A value
 * past 2³² is [Long.MAX_VALUE]: no address takes it, and the digits are never parsed whole, so a host of a million
 * digits costs one pass. */
private fun ipv4Number(part: String): Long? {
    if (part.isEmpty()) return null
    val (digits, radix) = when {
        part.startsWith("0x") || part.startsWith("0X") -> part.substring(2) to 16
        part.length > 1 && part[0] == '0' -> part.substring(1) to 8
        else -> part to 10
    }
    if (!digits.all { it.code < 0x80 && Character.digit(it, radix) >= 0 }) return null
    val significant = digits.trimStart('0')
    if (significant.isEmpty()) return 0
    if (significant.length > mapOf(16 to 8, 8 to 11, 10 to 10).getValue(radix)) return Long.MAX_VALUE
    return significant.toLong(radix)
}

private fun escape(value: String, attribute: Boolean): String {
    val out = StringBuilder(value.length + 16)
    for (c in value) when (c) {
        '&' -> out.append("&amp;")
        '<' -> out.append("&lt;")
        '>' -> out.append("&gt;")
        '\u00a0' -> out.append("&nbsp;")
        '"' -> if (attribute) out.append("&quot;") else out.append(c)
        else -> out.append(c)
    }
    return out.toString()
}

private fun String.replaceLoneSurrogates(): String {
    if (none { it.isSurrogate() }) return this
    val out = StringBuilder(length)
    var i = 0
    while (i < length) {
        val c = this[i]
        if (c.isHighSurrogate() && getOrNull(i + 1)?.isLowSurrogate() == true) { out.append(c).append(this[i + 1]); i += 2; continue }
        out.append(if (c.isSurrogate()) '\uFFFD' else c)
        i++
    }
    return out.toString()
}

private fun Char.asciiLowerChar() = if (this in 'A'..'Z') this + 32 else this
private fun String.asciiLower() = buildString(length) { for (c in this@asciiLower) append(c.asciiLowerChar()) }
private fun Char.isAsciiLetter() = this in 'a'..'z' || this in 'A'..'Z'
private fun Char.isAsciiDigit() = this in '0'..'9'
private fun Char.isAsciiLetterOrDigit() = isAsciiLetter() || isAsciiDigit()
private fun Char.isHexDigit() = isAsciiDigit() || this in 'a'..'f' || this in 'A'..'F'
