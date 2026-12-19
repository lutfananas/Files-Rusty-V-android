package com.rustyfiles.android.data

import org.w3c.dom.Element
import org.w3c.dom.Node
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.Closeable
import java.io.File
import java.math.BigDecimal
import java.math.MathContext
import java.text.DecimalFormat
import java.text.DecimalFormatSymbols
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import java.util.Base64
import java.util.Locale
import java.util.zip.ZipFile
import javax.xml.parsers.DocumentBuilderFactory
import kotlin.math.abs
import kotlin.math.roundToLong

/** One page of the in-app document viewer: a sheet of a workbook, or the whole of a text document or deck. */
data class DocPage(val title: String, val html: String)

data class OfficeDoc(val pages: List<DocPage>)

/** A document that can't be shown, with a sentence for the user. */
class OfficeException(message: String) : Exception(message)

/**
 * Word, Excel and PowerPoint files (and their OpenDocument cousins, and CSV) turned into self-contained HTML for the
 * in-app viewer. The HTML has no scripts and loads nothing from outside: every text is escaped, colours and sizes are
 * checked numbers, and pictures are inlined as data URIs. The layout is an approximation (no fonts, charts or
 * SmartArt), like a quick look, not an editor.
 */
object OfficeHtml {
    private val word = setOf("docx", "docm", "dotx", "dotm")
    private val excel = setOf("xlsx", "xlsm", "xltx", "xltm")
    private val powerpoint = setOf("pptx", "pptm", "ppsx", "ppsm", "potx", "potm")
    private val open = setOf("odt", "ott", "ods", "ots", "odp", "otp")
    private val table = setOf("csv", "tsv")

    fun canRender(name: String): Boolean {
        val ext = name.substringAfterLast('.', "").lowercase()
        return ext in word || ext in excel || ext in powerpoint || ext in open || ext in table
    }

    fun render(file: File, dark: Boolean = false, locale: Locale = Locale.getDefault()): OfficeDoc {
        val ext = file.extension.lowercase()
        val k = Html(dark)
        if (ext in table) return OfficeDoc(listOf(DocPage("Sheet 1", k.sheet(Csv.read(file, ext == "tsv")))))
        Pkg(file).use { p ->
            return when (ext) {
                in word -> OfficeDoc(listOf(DocPage("Document", k.doc(Word(p).body()))))
                in excel -> OfficeDoc(Excel(p, locale).sheets().map { (name, g) -> DocPage(name, k.sheet(g)) })
                in powerpoint -> OfficeDoc(listOf(DocPage("Slides", k.slides(Slides(p).render()))))
                "odt", "ott" -> OfficeDoc(listOf(DocPage("Document", k.doc(Odf(p).text()))))
                "ods", "ots" -> OfficeDoc(Odf(p).sheets().map { (name, g) -> DocPage(name, k.sheet(g)) })
                "odp", "otp" -> OfficeDoc(listOf(DocPage("Slides", k.slides(Odf(p).slides()))))
                else -> throw OfficeException("This kind of document can't be previewed.")
            }.also { if (it.pages.isEmpty()) throw OfficeException("This document has nothing to show.") }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Limits: a document is a zip of XML, so both can be made to expand without end.

private const val MAX_PART = 48L * 1024 * 1024
private const val MAX_IMAGE = 12L * 1024 * 1024
private const val MAX_IMAGES = 40L * 1024 * 1024
internal const val MAX_ROWS = 2000
internal const val MAX_COLS = 120
private const val EMU_PER_PX = 9525.0

// ---------------------------------------------------------------------------------------------------------------
// XML and package helpers

private fun parseXml(bytes: ByteArray): Element {
    val f = DocumentBuilderFactory.newInstance()
    f.isNamespaceAware = true
    runCatching { f.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true) }
    runCatching { f.setFeature("http://xml.org/sax/features/external-general-entities", false) }
    runCatching { f.setFeature("http://xml.org/sax/features/external-parameter-entities", false) }
    runCatching { f.isExpandEntityReferences = false }
    runCatching { f.isXIncludeAware = false }
    return f.newDocumentBuilder().parse(ByteArrayInputStream(bytes)).documentElement
}

private val Node.local: String get() = localName ?: nodeName.substringAfter(':')

private fun Element.kids(): Sequence<Element> = sequence {
    var n = firstChild
    while (n != null) {
        if (n is Element) yield(n)
        n = n.nextSibling
    }
}

private fun Element.kids(name: String) = kids().filter { it.local == name }
private fun Element.kid(name: String): Element? = kids().firstOrNull { it.local == name }
private fun Element.path(vararg names: String): Element? {
    var e: Element? = this
    for (n in names) e = e?.kid(n)
    return e
}

/** The first element called [name] below this one, depth first. */
private fun Element.find(name: String): Element? {
    for (k in kids()) {
        if (k.local == name) return k
        k.find(name)?.let { return it }
    }
    return null
}

private fun Element.attr(name: String): String? {
    val a = attributes
    for (i in 0 until a.length) {
        val x = a.item(i)
        if (x.local == name && x.namespaceURI?.endsWith("relationships") != true) return x.nodeValue
    }
    return null
}

/** An attribute in the relationships namespace (r:id, r:embed). */
private fun Element.rel(name: String): String? {
    val a = attributes
    for (i in 0 until a.length) {
        val x = a.item(i)
        if (x.local == name && x.namespaceURI?.endsWith("relationships") == true) return x.nodeValue
    }
    return null
}

private fun Element.int(name: String): Int? = attr(name)?.toIntOrNull()
private fun Element.long(name: String): Long? = attr(name)?.toLongOrNull()

/** An on/off property such as <w:b/> or <w:b w:val="0"/>. */
private fun Element?.on(): Boolean = this != null && attr("val")?.lowercase() !in setOf("0", "false", "off", "none")

/** An on/off attribute value: "1", "true" and "on" are on. */
private fun String?.on(): Boolean = this?.lowercase() in setOf("1", "true", "on")

internal fun esc(s: String): String {
    val sb = StringBuilder(s.length + 16)
    for (ch in s) when (ch) {
        '&' -> sb.append("&amp;")
        '<' -> sb.append("&lt;")
        '>' -> sb.append("&gt;")
        '"' -> sb.append("&quot;")
        '\'' -> sb.append("&#39;")
        else -> if (ch.code < 0x20 && ch != '\n' && ch != '\t') Unit else sb.append(ch)
    }
    return sb.toString()
}

/** A number for CSS, always with a dot. */
private fun n(d: Double): String {
    if (d.isNaN() || d.isInfinite()) return "0"
    val s = String.format(Locale.US, "%.3f", d).trimEnd('0').trimEnd('.')
    return if (s == "-0") "0" else s
}

private val HEX = Regex("^[0-9A-Fa-f]{6}$")

/** "FF0000" or "FFFF0000" (ARGB) to "#ff0000"; anything else to null, so nothing but a colour reaches the CSS. */
private fun hex(v: String?): String? {
    val s = v?.trim() ?: return null
    val six = if (s.length == 8) s.substring(2) else s
    return if (HEX.matches(six)) "#" + six.lowercase() else null
}

private class Rel(val target: String, val type: String, val external: Boolean)

private class Pkg(file: File) : Closeable {
    private val zip = try {
        ZipFile(file)
    } catch (e: Exception) {
        throw OfficeException("This file is damaged, or isn't really a .${file.extension} document.")
    }
    private var imageBudget = MAX_IMAGES

    fun has(path: String) = zip.getEntry(path) != null

    fun bytes(path: String, max: Long = MAX_PART): ByteArray? {
        val e = zip.getEntry(path) ?: return null
        zip.getInputStream(e).use { input ->
            val out = ByteArrayOutputStream()
            val buf = ByteArray(64 * 1024)
            var total = 0L
            while (true) {
                val r = input.read(buf)
                if (r < 0) break
                total += r
                if (total > max) return null
                out.write(buf, 0, r)
            }
            return out.toByteArray()
        }
    }

    /** A part that must be there. */
    fun xml(path: String): Element {
        val b = bytes(path) ?: throw OfficeException(if (has(path)) "This document is too large to preview." else "This document is damaged: part of it is missing.")
        return try {
            parseXml(b)
        } catch (e: Exception) {
            throw OfficeException("This document is damaged and can't be read.")
        }
    }

    fun xmlOrNull(path: String?): Element? = path?.let { p -> bytes(p)?.let { runCatching { parseXml(it) }.getOrNull() } }

    private val relCache = HashMap<String, Map<String, Rel>>()

    fun rels(part: String): Map<String, Rel> = relCache.getOrPut(part) {
        val dir = part.substringBeforeLast('/', "")
        val path = (if (dir.isEmpty()) "" else "$dir/") + "_rels/" + part.substringAfterLast('/') + ".rels"
        val root = xmlOrNull(path) ?: return@getOrPut emptyMap()
        root.kids("Relationship").mapNotNull { r ->
            val id = r.attr("Id") ?: return@mapNotNull null
            val t = r.attr("Target") ?: return@mapNotNull null
            val external = r.attr("TargetMode") == "External"
            id to Rel(if (external) t else resolve(dir, t), r.attr("Type") ?: "", external)
        }.toMap()
    }

    fun relOfType(part: String, type: String): String? = rels(part).values.firstOrNull { !it.external && it.type.endsWith("/$type") }?.target

    fun main(default: String): String = relOfType("", "officeDocument")?.takeIf { has(it) } ?: default

    /** A picture as a data URI, or null for formats a browser can't show (EMF, WMF, TIFF) and past the size budget. */
    fun image(path: String?): String? {
        if (path == null) return null
        val mime = when (path.substringAfterLast('.').lowercase()) {
            "png" -> "image/png"
            "jpg", "jpeg", "jpe" -> "image/jpeg"
            "gif" -> "image/gif"
            "bmp" -> "image/bmp"
            "webp" -> "image/webp"
            "svg" -> "image/svg+xml"
            else -> return null
        }
        val b = bytes(path, MAX_IMAGE) ?: return null
        if (b.size > imageBudget) return null
        imageBudget -= b.size
        return "data:$mime;base64," + Base64.getEncoder().encodeToString(b)
    }

    override fun close() = zip.close()

    companion object {
        fun resolve(dir: String, target: String): String {
            val t = runCatching { java.net.URLDecoder.decode(target.replace("+", "%2B"), "UTF-8") }.getOrDefault(target)
            val joined = if (t.startsWith("/")) t.drop(1) else if (dir.isEmpty()) t else "$dir/$t"
            val out = ArrayList<String>()
            for (seg in joined.split('/')) when (seg) {
                "", "." -> Unit
                ".." -> if (out.isNotEmpty()) out.removeAt(out.size - 1)
                else -> out.add(seg)
            }
            return out.joinToString("/")
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Page shells

private class Html(private val dark: Boolean) {
    private val bg = if (dark) "#1c1c1e" else "#e5e5ea"
    private val secondary = if (dark) "#8e8e93" else "#6c6c70"

    private fun shell(cls: String, css: String, body: String) = buildString {
        append("<!doctype html><html><head><meta charset=\"utf-8\">")
        append("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">")
        append("<style>*{box-sizing:border-box}html{-webkit-text-size-adjust:100%}")
        append("body{margin:0;background:$bg;font:15px/1.45 system-ui,-apple-system,Roboto,sans-serif;color:${if (dark) "#fff" else "#000"}}")
        append(".note{color:$secondary;font-size:13px;text-align:center;padding:14px}")
        append(css)
        append("</style></head><body class=\"$cls\">")
        append(body)
        append("</body></html>")
    }

    fun doc(body: String) = shell(
        "doc",
        "body{padding:14px 10px 40px}" +
            ".page{background:#fff;color:#000;max-width:840px;margin:0 auto;padding:clamp(22px,7vw,72px);border-radius:8px;" +
            "box-shadow:0 1px 3px rgba(0,0,0,.14),0 10px 30px rgba(0,0,0,.10);overflow-wrap:anywhere;line-height:1.35}" +
            ".page p{margin:0 0 .45em;white-space:pre-wrap;tab-size:4;min-height:1em}" +
            ".page h1,.page h2,.page h3,.page h4,.page h5,.page h6{margin:.8em 0 .35em;line-height:1.2;white-space:pre-wrap}" +
            ".page h1{font-size:1.9em}.page h2{font-size:1.45em}.page h3{font-size:1.2em}.page h4,.page h5,.page h6{font-size:1.05em}" +
            ".page .title{font-size:2.4em;font-weight:600;margin-top:0}" +
            ".page table{border-collapse:collapse;margin:.4em 0 .9em;max-width:100%}" +
            ".page td,.page th{border:1px solid #c7c7cc;padding:4px 7px;vertical-align:top}" +
            ".page td p{margin:0}.page img{max-width:100%;height:auto;vertical-align:middle}" +
            ".li{display:flex;gap:.4em}.li>.m{flex:none;min-width:1.2em;text-align:right}.li>p{flex:1}" +
            ".link{color:#0a5bd8;text-decoration:underline}",
        body,
    )

    fun sheet(g: Grid): String {
        val line = if (dark) "#38383a" else "#d1d1d6"
        val head = if (dark) "#2c2c2e" else "#f2f2f7"
        val cell = if (dark) "#1c1c1e" else "#fff"
        return shell(
            "sheet",
            "body{background:$cell}" +
                ".grid{border-collapse:separate;border-spacing:0;font-size:13px;line-height:1.3}" +
                ".grid td{border-right:1px solid $line;border-bottom:1px solid $line;padding:4px 7px;white-space:pre;" +
                "max-width:460px;overflow:hidden;text-overflow:ellipsis;background:$cell;vertical-align:bottom}" +
                ".grid td.n{text-align:right;font-variant-numeric:tabular-nums}.grid td.c{text-align:center}.grid td.r{text-align:right}" +
                ".grid th{position:sticky;top:0;z-index:1;background:$head;color:$secondary;font-weight:500;font-size:12px;" +
                "border-right:1px solid $line;border-bottom:1px solid $line;padding:3px 7px;text-align:center}" +
                ".grid tbody th{left:0;top:auto;min-width:38px}.grid thead th.corner{left:0;z-index:3}",
            g.html(),
        )
    }

    fun slides(body: String) = shell(
        "slides",
        "body{padding:14px 10px 30px}" +
            ".slide{position:relative;max-width:1000px;margin:0 auto;background:#fff;color:#000;overflow:hidden;container-type:inline-size;" +
            "border-radius:10px;box-shadow:0 1px 3px rgba(0,0,0,.16),0 10px 30px rgba(0,0,0,.12)}" +
            ".slide .sp{position:absolute;display:flex;flex-direction:column;overflow:visible;line-height:1.15}" +
            ".slide .sp p{margin:0;white-space:pre-wrap;overflow-wrap:anywhere}" +
            ".slide .pic{position:absolute;object-fit:fill}" +
            ".slide table{border-collapse:collapse;width:100%;height:100%}.slide td{border:1px solid #a1a1a6;padding:.4cqw .8cqw;vertical-align:top}" +
            ".slide .chart{background:#f2f2f7;color:#8e8e93;align-items:center;justify-content:center;font-size:2cqw;border-radius:1cqw}" +
            ".num{color:$secondary;font-size:12px;text-align:center;margin:6px 0 16px}",
        body,
    )
}

// ---------------------------------------------------------------------------------------------------------------
// Tables of cells (Excel, OpenDocument spreadsheets, CSV)

internal class GridCell(val text: String, val numeric: Boolean, val css: String = "", val align: String? = null)

internal class Grid {
    private val cells = HashMap<Long, GridCell>()
    private val merges = ArrayList<IntArray>()   // r1, c1, r2, c2 (0-based, inclusive)
    val widths = HashMap<Int, Int>()             // column -> px
    var rows = 0; private set
    var cols = 0; private set
    var truncated = false

    private fun key(r: Int, c: Int) = (r.toLong() shl 20) or c.toLong()

    fun put(r: Int, c: Int, cell: GridCell) {
        if (r >= MAX_ROWS || c >= MAX_COLS) { truncated = true; return }
        if (cell.text.isEmpty() && cell.css.isEmpty()) return
        cells[key(r, c)] = cell
        if (cell.text.isNotEmpty()) {
            rows = maxOf(rows, r + 1)
            cols = maxOf(cols, c + 1)
        }
    }

    fun merge(r1: Int, c1: Int, r2: Int, c2: Int) {
        if (r2 > r1 || c2 > c1) merges.add(intArrayOf(r1, c1, minOf(r2, MAX_ROWS - 1), minOf(c2, MAX_COLS - 1)))
    }

    fun html(): String {
        if (rows == 0) return "<p class=\"note\">This sheet is empty.</p>"
        val covered = HashSet<Long>()
        val spans = HashMap<Long, IntArray>()
        for (m in merges) {
            if (m[0] >= rows || m[1] >= cols) continue
            val r2 = minOf(m[2], rows - 1)
            val c2 = minOf(m[3], cols - 1)
            spans[key(m[0], m[1])] = intArrayOf(r2 - m[0] + 1, c2 - m[1] + 1)
            for (r in m[0]..r2) for (c in m[1]..c2) if (r != m[0] || c != m[1]) covered.add(key(r, c))
        }
        val sb = StringBuilder()
        sb.append("<table class=\"grid\"><thead><tr><th class=\"corner\"></th>")
        for (c in 0 until cols) {
            val w = widths[c]
            sb.append(if (w != null) "<th style=\"min-width:${w}px\">" else "<th>").append(colName(c)).append("</th>")
        }
        sb.append("</tr></thead><tbody>")
        for (r in 0 until rows) {
            sb.append("<tr><th>").append(r + 1).append("</th>")
            for (c in 0 until cols) {
                val k = key(r, c)
                if (k in covered) continue
                val cell = cells[k]
                val cls = when (cell?.align) {
                    "center" -> "c"
                    "right" -> "r"
                    "left" -> null
                    else -> if (cell?.numeric == true) "n" else null
                }
                sb.append("<td")
                if (cls != null) sb.append(" class=\"").append(cls).append('"')
                spans[k]?.let { s ->
                    if (s[0] > 1) sb.append(" rowspan=\"").append(s[0]).append('"')
                    if (s[1] > 1) sb.append(" colspan=\"").append(s[1]).append('"')
                }
                if (!cell?.css.isNullOrEmpty()) sb.append(" style=\"").append(cell!!.css).append('"')
                sb.append('>')
                if (cell != null) sb.append(esc(cell.text))
                sb.append("</td>")
            }
            sb.append("</tr>")
        }
        sb.append("</tbody></table>")
        if (truncated) sb.append("<p class=\"note\">Showing the first ${MAX_ROWS} rows and ${MAX_COLS} columns.</p>")
        return sb.toString()
    }

    companion object {
        fun colName(c: Int): String {
            var x = c + 1
            val sb = StringBuilder()
            while (x > 0) {
                val r = (x - 1) % 26
                sb.append('A' + r)
                x = (x - 1) / 26
            }
            return sb.reverse().toString()
        }

        /** "AB12" to (row 11, column 27), 0-based. */
        fun ref(s: String): Pair<Int, Int>? {
            var i = 0
            var col = 0
            while (i < s.length && s[i].isLetter()) {
                col = col * 26 + (s[i].uppercaseChar() - 'A' + 1)
                i++
                if (col > 20000) return null
            }
            val row = s.substring(i).toIntOrNull() ?: return null
            if (col == 0 || row < 1) return null
            return (row - 1) to (col - 1)
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// CSV and TSV

internal object Csv {
    private val NUMBER = Regex("^[-+]?[\\d.,  ]*\\d%?$")

    fun read(file: File, tab: Boolean): Grid {
        val max = 8L * 1024 * 1024
        val bytes = file.inputStream().use { it.readNBytes(max.toInt()) }
        val g = Grid()
        if (file.length() > max) g.truncated = true
        var text = String(bytes, Charsets.UTF_8)
        if (text.startsWith('\uFEFF')) text = text.substring(1)
        val first = text.lineSequence().firstOrNull() ?: ""
        val sep = if (tab) '\t' else listOf(',', ';', '\t', '|').maxByOrNull { d -> first.count { it == d } }?.takeIf { d -> first.count { it == d } > 0 } ?: ','
        var r = 0
        var c = 0
        val field = StringBuilder()
        var quoted = false
        var i = 0
        fun endField() {
            val s = field.toString()
            g.put(r, c, GridCell(s, NUMBER.matches(s.trim())))
            field.setLength(0)
            c++
        }
        while (i < text.length && r < MAX_ROWS) {
            val ch = text[i]
            if (quoted) {
                if (ch == '"') {
                    if (i + 1 < text.length && text[i + 1] == '"') { field.append('"'); i++ } else quoted = false
                } else field.append(ch)
            } else when (ch) {
                '"' -> if (field.isEmpty()) quoted = true else field.append(ch)
                sep -> endField()
                '\r' -> Unit
                '\n' -> { endField(); r++; c = 0 }
                else -> field.append(ch)
            }
            i++
        }
        if (r >= MAX_ROWS && i < text.length) g.truncated = true
        if (field.isNotEmpty() || c > 0) endField()
        return g
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Word (.docx)

private class Word(private val p: Pkg) {
    private val main = p.main("word/document.xml")
    private val rels = p.rels(main)
    private val headings = HashMap<String, Int>()               // styleId -> 0 (title) or 1..6
    private val styleEls = HashMap<String, Element>()
    private val styleCss = HashMap<String, String>()
    private var defaultStyle: String? = null
    private var baseCss = "font-size:11pt"
    private val lists = HashMap<String, Map<Int, Pair<String, String>>>()  // numId -> level -> (format, text)
    private val starts = HashMap<String, Map<Int, Int>>()
    private val counters = HashMap<String, IntArray>()

    init {
        styles()
        numbering()
    }

    fun body(): String {
        val body = p.xml(main).kid("body") ?: throw OfficeException("This document is empty.")
        val sb = StringBuilder()
        val css = baseCss + (defaultStyle?.let { cssOfStyle(it) } ?: "")
        sb.append("<div class=\"page\" style=\"").append(css).append("\">")
        blocks(body, sb)
        sb.append("</div>")
        return sb.toString()
    }

    private fun styles() {
        val s = p.xmlOrNull(p.relOfType(main, "styles") ?: "word/styles.xml") ?: return
        s.path("docDefaults", "rPrDefault", "rPr")?.let { baseCss = "font-size:11pt;" + runCss(it) }
        for (st in s.kids("style")) {
            val id = st.attr("styleId") ?: continue
            styleEls[id] = st
            if (st.attr("type") == "paragraph" && st.attr("default").on()) defaultStyle = id
            val name = st.kid("name")?.attr("val")?.lowercase() ?: ""
            val lvl = when {
                name == "title" -> 0
                name.startsWith("heading ") -> name.removePrefix("heading ").trim().toIntOrNull()
                else -> st.path("pPr", "outlineLvl")?.int("val")?.plus(1)
            }
            if (lvl != null && lvl in 0..6) headings[id] = lvl
        }
    }

    private fun cssOfStyle(id: String, depth: Int = 0): String = styleCss.getOrPut(id) {
        val st = styleEls[id] ?: return@getOrPut ""
        val parent = st.kid("basedOn")?.attr("val")?.takeIf { depth < 6 }?.let { cssOfStyle(it, depth + 1) } ?: ""
        parent + runCss(st.kid("rPr")) + paraCss(st.kid("pPr"))
    }

    private fun numbering() {
        val n = p.xmlOrNull(p.relOfType(main, "numbering") ?: "word/numbering.xml") ?: return
        val abstract = HashMap<String, Pair<Map<Int, Pair<String, String>>, Map<Int, Int>>>()
        for (a in n.kids("abstractNum")) {
            val id = a.attr("abstractNumId") ?: continue
            val levels = HashMap<Int, Pair<String, String>>()
            val st = HashMap<Int, Int>()
            for (l in a.kids("lvl")) {
                val i = l.int("ilvl") ?: continue
                levels[i] = (l.kid("numFmt")?.attr("val") ?: "decimal") to (l.kid("lvlText")?.attr("val") ?: "")
                l.kid("start")?.int("val")?.let { st[i] = it }
            }
            abstract[id] = levels to st
        }
        for (num in n.kids("num")) {
            val id = num.attr("numId") ?: continue
            val a = abstract[num.kid("abstractNumId")?.attr("val") ?: continue] ?: continue
            lists[id] = a.first
            starts[id] = a.second
        }
    }

    private fun marker(numId: String, ilvl: Int): String? {
        if (numId == "0") return null
        val levels = lists[numId] ?: return "•"
        val (fmt, text) = levels[ilvl] ?: ("bullet" to "")
        if (fmt == "bullet" || fmt == "none") {
            if (fmt == "none") return ""
            val ch = text.firstOrNull()
            return if (ch == null || ch.code in 0xE000..0xF8FF || ch.isLetterOrDigit()) listOf("•", "◦", "▪")[ilvl % 3] else text
        }
        val arr = counters.getOrPut(numId) { IntArray(9) }
        val lvl = ilvl.coerceIn(0, 8)
        if (arr[lvl] == 0) arr[lvl] = (starts[numId]?.get(lvl) ?: 1) - 1
        arr[lvl]++
        for (j in lvl + 1 until 9) arr[j] = 0
        return Regex("%([1-9])").replace(text.ifEmpty { "%${lvl + 1}." }) { m ->
            val k = m.groupValues[1].toInt() - 1
            val v = arr[k].coerceAtLeast(starts[numId]?.get(k) ?: 1)
            numberText(v, levels[k]?.first ?: "decimal")
        }
    }

    private fun blocks(container: Element, sb: StringBuilder) {
        for (k in container.kids()) when (k.local) {
            "p" -> para(k, sb)
            "tbl" -> table(k, sb)
            "sdt" -> k.kid("sdtContent")?.let { blocks(it, sb) }
            "customXml", "ins", "moveTo" -> blocks(k, sb)
        }
    }

    private fun paraCss(pPr: Element?): String {
        if (pPr == null) return ""
        val sb = StringBuilder()
        when (pPr.kid("jc")?.attr("val")) {
            "center" -> sb.append("text-align:center;")
            "right", "end" -> sb.append("text-align:right;")
            "both", "distribute" -> sb.append("text-align:justify;")
        }
        val ind = pPr.kid("ind")
        val left = ind?.let { it.int("left") ?: it.int("start") }
        if (left != null && left > 0 && pPr.kid("numPr") == null) sb.append("margin-left:").append(n((left / 20.0).coerceAtMost(240.0))).append("pt;")
        pPr.kid("shd")?.attr("fill")?.let(::hex)?.let { sb.append("background:").append(it).append(';') }
        return sb.toString()
    }

    private fun para(p: Element, sb: StringBuilder) {
        val pPr = p.kid("pPr")
        val styleId = pPr?.kid("pStyle")?.attr("val")
        val level = styleId?.let { headings[it] } ?: pPr?.kid("outlineLvl")?.int("val")?.plus(1)?.takeIf { it in 1..6 }
        val tag = when (level) {
            null -> "p"
            0 -> "h1"
            else -> "h$level"
        }
        val css = (styleId?.let { cssOfStyle(it) } ?: "") + paraCss(pPr)
        val content = StringBuilder()
        inline(p, content)
        val numPr = pPr?.kid("numPr") ?: styleId?.let { styleEls[it]?.path("pPr", "numPr") }
        val mark = numPr?.let { np ->
            val id = np.kid("numId")?.attr("val") ?: return@let null
            marker(id, np.kid("ilvl")?.int("val") ?: 0)
        }
        val open = buildString {
            append('<').append(tag)
            if (level == 0) append(" class=\"title\"")
            if (css.isNotEmpty()) append(" style=\"").append(css).append('"')
            append('>')
        }
        if (mark != null) {
            val ilvl = numPr.kid("ilvl")?.int("val") ?: 0
            sb.append("<div class=\"li\" style=\"margin-left:").append(n(0.3 + ilvl * 1.5)).append("em\"><span class=\"m\">").append(esc(mark)).append("</span>")
            sb.append(open).append(content).append("</").append(tag).append("></div>")
        } else {
            sb.append(open).append(content).append("</").append(tag).append('>')
        }
    }

    private fun inline(container: Element, sb: StringBuilder, link: Boolean = false) {
        for (k in container.kids()) when (k.local) {
            "r" -> run(k, sb, link)
            "hyperlink" -> inline(k, sb, true)
            "ins", "smartTag", "customXml", "fldSimple", "moveTo", "bdo", "dir" -> inline(k, sb, link)
            "sdt" -> k.kid("sdtContent")?.let { inline(it, sb, link) }
            "oMath", "oMathPara" -> sb.append("<i>").append(esc(k.textContent ?: "")).append("</i>")
        }
    }

    private fun runCss(rPr: Element?): String {
        if (rPr == null) return ""
        val sb = StringBuilder()
        if (rPr.kid("b") != null) sb.append(if (rPr.kid("b").on()) "font-weight:700;" else "font-weight:400;")
        if (rPr.kid("i") != null) sb.append(if (rPr.kid("i").on()) "font-style:italic;" else "font-style:normal;")
        val u = rPr.kid("u")?.attr("val")
        val strike = rPr.kid("strike").on() || rPr.kid("dstrike").on()
        if ((u != null && u != "none") || strike) sb.append("text-decoration:").append(if (u != null && u != "none") "underline " else "").append(if (strike) "line-through" else "").append(';')
        hex(rPr.kid("color")?.attr("val"))?.let { sb.append("color:").append(it).append(';') }
        rPr.kid("sz")?.attr("val")?.toDoubleOrNull()?.let { if (it in 2.0..400.0) sb.append("font-size:").append(n(it / 2)).append("pt;") }
        (highlight(rPr.kid("highlight")?.attr("val")) ?: hex(rPr.kid("shd")?.attr("fill")))?.let { sb.append("background:").append(it).append(';') }
        if (rPr.kid("caps").on()) sb.append("text-transform:uppercase;")
        if (rPr.kid("smallCaps").on()) sb.append("font-variant:small-caps;")
        rPr.kid("rFonts")?.let { f -> family(f.attr("ascii") ?: f.attr("hAnsi"))?.let { sb.append("font-family:").append(it).append(';') } }
        return sb.toString()
    }

    private fun run(r: Element, sb: StringBuilder, link: Boolean) {
        val rPr = r.kid("rPr")
        val inner = StringBuilder()
        for (k in r.kids()) when (k.local) {
            "t" -> inner.append(esc(k.textContent ?: ""))
            "tab", "ptab" -> inner.append('\t')
            "br", "cr" -> inner.append("<br>")
            "noBreakHyphen" -> inner.append('‑')
            "drawing", "pict", "object" -> picture(k)?.let { inner.append(it) }
            "AlternateContent" -> (k.kid("Choice") ?: k.kid("Fallback"))?.let { c -> picture(c)?.let { inner.append(it) } }
        }
        if (inner.isEmpty()) return
        val css = (rPr?.kid("rStyle")?.attr("val")?.let { cssOfStyle(it) } ?: "") + runCss(rPr)
        val va = rPr?.kid("vertAlign")?.attr("val")
        val cls = if (link) " class=\"link\"" else ""
        if (va == "superscript") sb.append("<sup>") else if (va == "subscript") sb.append("<sub>")
        if (css.isNotEmpty() || link) sb.append("<span").append(cls).append(if (css.isNotEmpty()) " style=\"$css\"" else "").append('>').append(inner).append("</span>") else sb.append(inner)
        if (va == "superscript") sb.append("</sup>") else if (va == "subscript") sb.append("</sub>")
    }

    private fun picture(e: Element): String? {
        val id = e.find("blip")?.rel("embed") ?: e.find("imagedata")?.rel("id") ?: return null
        val rel = rels[id]?.takeIf { !it.external } ?: return null
        val src = p.image(rel.target) ?: return null
        val w = e.find("extent")?.long("cx")?.let { it / EMU_PER_PX }
        return "<img src=\"$src\"" + (if (w != null && w > 0) " style=\"width:${n(w)}px\"" else "") + " alt=\"\">"
    }

    private class OutCell(val html: String, val span: Int, val css: String, var rowspan: Int = 1, val hidden: Boolean = false)

    private fun table(t: Element, sb: StringBuilder) {
        val rows = ArrayList<List<OutCell>>()
        val origin = HashMap<Int, OutCell>()
        for (tr in t.kids("tr")) {
            val out = ArrayList<OutCell>()
            var col = 0
            val cells = tr.kids().flatMap { if (it.local == "sdt") it.kid("sdtContent")?.kids() ?: emptySequence() else sequenceOf(it) }.filter { it.local == "tc" }
            for (tc in cells) {
                val tcPr = tc.kid("tcPr")
                val span = tcPr?.kid("gridSpan")?.int("val")?.coerceIn(1, 64) ?: 1
                val vm = tcPr?.kid("vMerge")
                if (vm != null && vm.attr("val") != "restart") {
                    origin[col]?.let { it.rowspan++ }
                    out.add(OutCell("", span, "", hidden = true))
                } else {
                    val inner = StringBuilder()
                    blocks(tc, inner)
                    val fill = hex(tcPr?.kid("shd")?.attr("fill"))
                    val cell = OutCell(inner.toString(), span, if (fill != null) "background:$fill" else "")
                    out.add(cell)
                    if (vm != null) origin[col] = cell else origin.remove(col)
                }
                col += span
            }
            rows.add(out)
        }
        sb.append("<table>")
        for (r in rows) {
            sb.append("<tr>")
            for (c in r) {
                if (c.hidden) continue
                sb.append("<td")
                if (c.span > 1) sb.append(" colspan=\"").append(c.span).append('"')
                if (c.rowspan > 1) sb.append(" rowspan=\"").append(c.rowspan).append('"')
                if (c.css.isNotEmpty()) sb.append(" style=\"").append(c.css).append('"')
                sb.append('>').append(c.html).append("</td>")
            }
            sb.append("</tr>")
        }
        sb.append("</table>")
    }

    companion object {
        private val marks = mapOf(
            "yellow" to "#ffff00", "green" to "#00ff00", "cyan" to "#00ffff", "magenta" to "#ff00ff", "blue" to "#0000ff",
            "red" to "#ff0000", "darkBlue" to "#000080", "darkCyan" to "#008080", "darkGreen" to "#008000",
            "darkMagenta" to "#800080", "darkRed" to "#800000", "darkYellow" to "#808000", "darkGray" to "#808080",
            "lightGray" to "#c0c0c0", "black" to "#000000", "white" to "#ffffff",
        )

        fun highlight(v: String?) = v?.let { marks[it] }
    }
}

private fun family(name: String?): String? {
    val f = name?.lowercase() ?: return null
    return when {
        listOf("courier", "consolas", "mono", "menlo", "code").any { it in f } -> "monospace"
        listOf("times", "cambria", "georgia", "garamond", "serif", "book", "palatino", "baskerville", "minion").any { it in f } && "sans" !in f -> "serif"
        else -> null
    }
}

private fun numberText(v: Int, fmt: String): String = when (fmt) {
    "lowerLetter" -> letters(v).lowercase()
    "upperLetter" -> letters(v)
    "lowerRoman" -> roman(v).lowercase()
    "upperRoman" -> roman(v)
    else -> v.toString()
}

private fun letters(v: Int): String = if (v <= 0) "" else Grid.colName(v - 1)

private fun roman(v: Int): String {
    if (v <= 0 || v >= 4000) return v.toString()
    val nums = intArrayOf(1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1)
    val syms = arrayOf("M", "CM", "D", "CD", "C", "XC", "L", "XL", "X", "IX", "V", "IV", "I")
    var x = v
    val sb = StringBuilder()
    for (i in nums.indices) while (x >= nums[i]) { sb.append(syms[i]); x -= nums[i] }
    return sb.toString()
}

// ---------------------------------------------------------------------------------------------------------------
// Excel (.xlsx)

private class Excel(private val p: Pkg, private val locale: Locale) {
    private val main = p.main("xl/workbook.xml")
    private val shared = ArrayList<String>()
    private val formats = HashMap<Int, String>()
    private val xfs = ArrayList<Xf>()
    private var date1904 = false

    private class Xf(val fmt: Int, val css: String, val align: String?)

    fun sheets(): List<Pair<String, Grid>> {
        val wb = p.xml(main)
        date1904 = wb.kid("workbookPr")?.attr("date1904").on()
        val rels = p.rels(main)
        p.xmlOrNull(p.relOfType(main, "sharedStrings"))?.kids("si")?.forEach { shared.add(textOf(it)) }
        styles(p.xmlOrNull(p.relOfType(main, "styles")))
        val out = ArrayList<Pair<String, Grid>>()
        for (s in wb.kid("sheets")?.kids("sheet") ?: emptySequence()) {
            if (s.attr("state") == "hidden" || s.attr("state") == "veryHidden") continue
            val name = s.attr("name") ?: "Sheet ${out.size + 1}"
            val rel = rels[s.rel("id") ?: continue]?.takeIf { !it.external && it.type.endsWith("/worksheet") } ?: continue
            out.add(name to sheet(p.xml(rel.target)))
        }
        return out
    }

    /** The text of a shared or inline string, leaving out the phonetic guides. */
    private fun textOf(e: Element): String {
        val sb = StringBuilder()
        fun walk(x: Element) {
            for (k in x.kids()) when (k.local) {
                "t" -> sb.append(k.textContent ?: "")
                "rPh" -> Unit
                else -> walk(k)
            }
        }
        walk(e)
        return sb.toString()
    }

    private fun styles(s: Element?) {
        if (s == null) return
        s.kid("numFmts")?.kids("numFmt")?.forEach { f -> f.int("numFmtId")?.let { id -> formats[id] = f.attr("formatCode") ?: "" } }
        val fonts = s.kid("fonts")?.kids("font")?.map { f ->
            buildString {
                if (f.kid("b").on()) append("font-weight:700;")
                if (f.kid("i").on()) append("font-style:italic;")
                if (f.kid("u") != null && f.kid("u")?.attr("val") != "none") append("text-decoration:underline;")
                if (f.kid("strike").on()) append("text-decoration:line-through;")
                hex(f.kid("color")?.attr("rgb"))?.takeIf { it != "#000000" }?.let { append("color:").append(it).append(';') }
            }
        }?.toList() ?: emptyList()
        val fills = s.kid("fills")?.kids("fill")?.map { f ->
            val pf = f.kid("patternFill")
            if (pf?.attr("patternType") == "solid") hex(pf.kid("fgColor")?.attr("rgb"))?.let { "background:$it;color:#000;" } ?: "" else ""
        }?.toList() ?: emptyList()
        for (xf in s.kid("cellXfs")?.kids("xf") ?: emptySequence()) {
            val font = xf.int("fontId")?.let { fonts.getOrNull(it) } ?: ""
            val fill = xf.int("fillId")?.let { fills.getOrNull(it) } ?: ""
            // a font colour on a filled cell wins over the fill's black
            xfs.add(Xf(xf.int("numFmtId") ?: 0, fill + font, xf.kid("alignment")?.attr("horizontal")))
        }
    }

    private fun sheet(ws: Element): Grid {
        val g = Grid()
        ws.kid("cols")?.kids("col")?.forEach { c ->
            val w = c.attr("width")?.toDoubleOrNull() ?: return@forEach
            val px = (w * 7 + 5).toInt().coerceIn(24, 480)
            val from = (c.int("min") ?: return@forEach) - 1
            val to = minOf((c.int("max") ?: (from + 1)) - 1, MAX_COLS - 1)
            for (i in from..to) g.widths[i] = px
        }
        var rowIndex = -1
        for (row in ws.kid("sheetData")?.kids("row") ?: emptySequence()) {
            rowIndex = (row.int("r") ?: (rowIndex + 2)) - 1
            if (rowIndex >= MAX_ROWS) { g.truncated = true; break }
            var colIndex = -1
            for (c in row.kids("c")) {
                val ref = c.attr("r")?.let { Grid.ref(it) }
                colIndex = ref?.second ?: (colIndex + 1)
                val xf = c.int("s")?.let { xfs.getOrNull(it) }
                val v = c.kid("v")?.textContent
                val (text, numeric) = when (c.attr("t")) {
                    "s" -> (v?.trim()?.toIntOrNull()?.let { shared.getOrNull(it) } ?: "") to false
                    "inlineStr" -> (c.kid("is")?.let { textOf(it) } ?: "") to false
                    "str" -> (v ?: "") to false
                    "b" -> (if (v?.trim() == "1") "TRUE" else "FALSE") to false
                    "e" -> (v ?: "") to false
                    "d" -> (v ?: "") to true
                    else -> (v?.trim()?.toDoubleOrNull()?.let { number(it, xf?.fmt ?: 0) } ?: v ?: "") to true
                }
                g.put(rowIndex, colIndex, GridCell(text, numeric, xf?.css ?: "", xf?.align))
            }
        }
        ws.kid("mergeCells")?.kids("mergeCell")?.forEach { m ->
            val parts = m.attr("ref")?.split(':') ?: return@forEach
            val a = Grid.ref(parts[0]) ?: return@forEach
            val b = parts.getOrNull(1)?.let { Grid.ref(it) } ?: return@forEach
            g.merge(a.first, a.second, b.first, b.second)
        }
        return g
    }

    private fun number(v: Double, id: Int): String {
        val code = formats[id] ?: builtIn[id] ?: "General"
        val section = code.split(';').first()
        val plain = section.replace(Regex("\"[^\"]*\"|\\\\.|_.|\\*."), "").replace(Regex("\\[(?![hms]\\])[^]]*]"), "")
        if (id in 14..22 || id in 45..47 || (plain.contains(Regex("[yYdD]|[hH]|(?<![#0])[mM]")) && !plain.contains('#') && !plain.contains("0."))) {
            return date(v, plain)
        }
        if (section == "General" || section.isBlank()) return general(v)
        if (section == "@") return general(v)
        val percent = plain.contains('%')
        val x = if (percent) v * 100 else v
        val decimals = Regex("\\.([0#?]+)").find(plain)?.groupValues?.get(1)?.length ?: 0
        val grouping = plain.contains(Regex("[#0],[#0]"))
        if (plain.contains('E') || plain.contains('e')) return general(v)
        val df = DecimalFormat("", DecimalFormatSymbols.getInstance(locale)).apply {
            isGroupingUsed = grouping
            groupingSize = 3
            minimumFractionDigits = decimals
            maximumFractionDigits = decimals
            roundingMode = java.math.RoundingMode.HALF_UP
        }
        val (prefix, suffix) = affixes(section)
        val body = df.format(abs(x))
        val neg = x < 0 && body.any { it in '1'..'9' }
        val parenNeg = code.split(';').getOrNull(1)?.contains('(') == true
        val sign = if (neg && !parenNeg) "-" else ""
        val core = sign + prefix + body + suffix + if (percent) "%" else ""
        return if (neg && parenNeg) "($core)" else core
    }

    private fun affixes(section: String): Pair<String, String> {
        val first = section.indexOfFirst { it == '0' || it == '#' || it == '?' }.let { if (it < 0) section.length else it }
        fun literal(s: String) = buildString {
            Regex("\"([^\"]*)\"|\\[\\$([^-\\]]*)[^\\]]*]|\\\\(.)|([$€£¥])").findAll(s).forEach { m ->
                append(m.groupValues.drop(1).firstOrNull { it.isNotEmpty() } ?: "")
            }
        }
        val pre = literal(section.substring(0, first))
        val post = literal(section.substring(first)).removeSuffix("%")
        return pre to post
    }

    private fun general(v: Double): String {
        if (v == Math.floor(v) && abs(v) < 1e15) return v.toLong().toString()
        val bd = BigDecimal(v).round(MathContext(10)).stripTrailingZeros()
        val s = bd.toPlainString()
        val sep = DecimalFormatSymbols.getInstance(locale).decimalSeparator
        return if (sep == '.') s else s.replace('.', sep)
    }

    private fun date(v: Double, plain: String): String {
        val base = if (date1904) LocalDateTime.of(1904, 1, 1, 0, 0) else LocalDateTime.of(1899, 12, 30, 0, 0)
        val millis = (v * 86_400_000.0).roundToLong()
        val t = base.plusSeconds(Math.floorDiv(millis, 1000L)).plusNanos(Math.floorMod(millis, 1000L) * 1_000_000L)
        val hasDate = plain.contains(Regex("[yYdD]")) || plain.isBlank()
        val hasTime = plain.contains(Regex("[hHsS]"))
        val pattern = when {
            hasDate && hasTime -> "yyyy-MM-dd HH:mm"
            hasTime -> if (plain.contains(Regex("[sS]"))) "HH:mm:ss" else "HH:mm"
            else -> "yyyy-MM-dd"
        }
        return t.format(DateTimeFormatter.ofPattern(pattern, locale))
    }

    companion object {
        val builtIn = mapOf(
            0 to "General", 1 to "0", 2 to "0.00", 3 to "#,##0", 4 to "#,##0.00", 9 to "0%", 10 to "0.00%", 11 to "0.00E+00",
            12 to "General", 13 to "General", 37 to "#,##0 ;(#,##0)", 38 to "#,##0 ;(#,##0)", 39 to "#,##0.00;(#,##0.00)",
            40 to "#,##0.00;(#,##0.00)", 48 to "##0.0E+0", 49 to "@",
        )
    }
}

// ---------------------------------------------------------------------------------------------------------------
// PowerPoint (.pptx)

private class Slides(private val p: Pkg) {
    private val main = p.main("ppt/presentation.xml")
    private var cx = 9144000.0
    private var cy = 6858000.0
    private val wpt get() = cx / 12700.0

    private class Box(val x: Double, val y: Double, val w: Double, val h: Double, val rot: Double = 0.0)
    private class Ph(val box: Box?, val anchor: String?)

    /** Maps group child coordinates to slide coordinates. */
    private class Tr(val sx: Double = 1.0, val tx: Double = 0.0, val sy: Double = 1.0, val ty: Double = 0.0) {
        fun map(b: Box) = Box(b.x * sx + tx, b.y * sy + ty, b.w * sx, b.h * sy, b.rot)
    }

    private class Part(val path: String, val root: Element, val rels: Map<String, Rel>) {
        val phs = HashMap<String, Ph>()
    }

    private class Ctx(val part: Part, val layout: Part?, val master: Part?, val theme: Map<String, String>)

    /** Text defaults from the master: for title, body and other text, per level, (size in pt, colour, bullet). */
    private class Defaults(val size: Array<Double?>, val color: Array<String?>, val bullet: Array<Boolean>)

    private val parts = HashMap<String, Part?>()
    private val themes = HashMap<String, Map<String, String>>()
    private val defaults = HashMap<String, Map<String, Defaults>>()

    fun render(): String {
        val pres = p.xml(main)
        pres.kid("sldSz")?.let { s ->
            s.long("cx")?.takeIf { it > 0 }?.let { cx = it.toDouble() }
            s.long("cy")?.takeIf { it > 0 }?.let { cy = it.toDouble() }
        }
        val rels = p.rels(main)
        val slides = pres.kid("sldIdLst")?.kids("sldId")?.mapNotNull { rels[it.rel("id") ?: return@mapNotNull null]?.takeIf { r -> !r.external }?.target }?.toList() ?: emptyList()
        if (slides.isEmpty()) throw OfficeException("This presentation has no slides.")
        val sb = StringBuilder()
        slides.forEachIndexed { i, path ->
            if (p.xmlOrNull(path)?.attr("show") == "0") return@forEachIndexed
            sb.append(slide(path))
            sb.append("<div class=\"num\">").append(i + 1).append(" of ").append(slides.size).append("</div>")
        }
        return sb.toString()
    }

    private fun part(path: String?): Part? {
        if (path == null) return null
        return parts.getOrPut(path) {
            val root = p.xmlOrNull(path) ?: return@getOrPut null
            Part(path, root, p.rels(path)).also { pt ->
                root.path("cSld", "spTree")?.let { collectPhs(it, pt) }
            }
        }
    }

    private fun collectPhs(tree: Element, pt: Part) {
        for (k in tree.kids()) {
            if (k.local == "grpSp") { collectPhs(k, pt); continue }
            val ph = k.find("nvPr")?.kid("ph") ?: continue
            val box = box(k.kid("spPr") ?: k.kid("xfrm"))
            val info = Ph(box, k.path("txBody", "bodyPr")?.attr("anchor"))
            ph.attr("idx")?.let { pt.phs.putIfAbsent("idx:$it", info) }
            pt.phs.putIfAbsent("type:" + (ph.attr("type") ?: "body"), info)
        }
    }

    private fun box(e: Element?): Box? {
        val x = (if (e?.local == "xfrm") e else e?.kid("xfrm")) ?: return null
        val off = x.kid("off") ?: return null
        val ext = x.kid("ext") ?: return null
        return Box(
            off.attr("x")?.toDoubleOrNull() ?: 0.0, off.attr("y")?.toDoubleOrNull() ?: 0.0,
            ext.attr("cx")?.toDoubleOrNull() ?: 0.0, ext.attr("cy")?.toDoubleOrNull() ?: 0.0,
            (x.attr("rot")?.toDoubleOrNull() ?: 0.0) / 60000.0,
        )
    }

    private fun theme(master: Part?): Map<String, String> {
        if (master == null) return emptyMap()
        return themes.getOrPut(master.path) {
            val t = p.xmlOrNull(master.rels.values.firstOrNull { it.type.endsWith("/theme") }?.target) ?: return@getOrPut emptyMap()
            val scheme = t.find("clrScheme") ?: return@getOrPut emptyMap()
            val m = HashMap<String, String>()
            for (c in scheme.kids()) {
                val v = c.kid("srgbClr")?.attr("val") ?: c.kid("sysClr")?.attr("lastClr")
                hex(v)?.let { m[c.local] = it }
            }
            m["tx1"] = m["dk1"] ?: "#000000"; m["bg1"] = m["lt1"] ?: "#ffffff"
            m["tx2"] = m["dk2"] ?: "#44546a"; m["bg2"] = m["lt2"] ?: "#e7e6e6"
            m
        }
    }

    private fun textDefaults(master: Part?, theme: Map<String, String>): Map<String, Defaults> {
        if (master == null) return emptyMap()
        return defaults.getOrPut(master.path) {
            val styles = master.root.kid("txStyles") ?: return@getOrPut emptyMap()
            mapOf("title" to "titleStyle", "body" to "bodyStyle", "other" to "otherStyle").mapValues { (_, name) ->
                val st = styles.kid(name)
                val size = arrayOfNulls<Double>(9)
                val color = arrayOfNulls<String>(9)
                val bullet = Array(9) { false }
                for (i in 0 until 9) {
                    val l = st?.kid("lvl${i + 1}pPr") ?: continue
                    size[i] = l.kid("defRPr")?.attr("sz")?.toDoubleOrNull()?.div(100)
                    color[i] = color(l.kid("defRPr"), theme)
                    bullet[i] = l.kid("buChar") != null || l.kid("buAutoNum") != null
                }
                Defaults(size, color, bullet)
            }
        }
    }

    /** The colour of the solidFill (or a direct colour element) inside [e], with lumMod/lumOff applied. */
    private fun color(e: Element?, theme: Map<String, String>): String? {
        val fill = e?.kid("solidFill") ?: e?.takeIf { it.local in setOf("solidFill", "fontRef", "fillRef", "lnRef", "gs") } ?: return null
        val c = fill.kids().firstOrNull() ?: return null
        val base = when (c.local) {
            "srgbClr" -> hex(c.attr("val"))
            "schemeClr" -> theme[c.attr("val")]
            "sysClr" -> hex(c.attr("lastClr"))
            "prstClr" -> when (c.attr("val")) { "black" -> "#000000"; "white" -> "#ffffff"; "red" -> "#ff0000"; else -> null }
            else -> null
        } ?: return null
        val mod = c.kid("lumMod")?.attr("val")?.toDoubleOrNull()?.div(100000)
        val off = c.kid("lumOff")?.attr("val")?.toDoubleOrNull()?.div(100000)
        return if (mod == null && off == null) base else lum(base, mod ?: 1.0, off ?: 0.0)
    }

    private fun lum(hex: String, mod: Double, off: Double): String {
        val r = hex.substring(1, 3).toInt(16) / 255.0
        val g = hex.substring(3, 5).toInt(16) / 255.0
        val b = hex.substring(5, 7).toInt(16) / 255.0
        val max = maxOf(r, g, b)
        val min = minOf(r, g, b)
        var h = 0.0
        var s = 0.0
        var l = (max + min) / 2
        if (max != min) {
            val d = max - min
            s = if (l > 0.5) d / (2 - max - min) else d / (max + min)
            h = when (max) {
                r -> ((g - b) / d + (if (g < b) 6 else 0))
                g -> (b - r) / d + 2
                else -> (r - g) / d + 4
            } / 6
        }
        l = (l * mod + off).coerceIn(0.0, 1.0)
        fun hue(p: Double, q: Double, t0: Double): Double {
            var t = t0
            if (t < 0) t += 1.0
            if (t > 1) t -= 1.0
            return when {
                t < 1.0 / 6 -> p + (q - p) * 6 * t
                t < 1.0 / 2 -> q
                t < 2.0 / 3 -> p + (q - p) * (2.0 / 3 - t) * 6
                else -> p
            }
        }
        val (rr, gg, bb) = if (s == 0.0) Triple(l, l, l) else {
            val q = if (l < 0.5) l * (1 + s) else l + s - l * s
            val pp = 2 * l - q
            Triple(hue(pp, q, h + 1.0 / 3), hue(pp, q, h), hue(pp, q, h - 1.0 / 3))
        }
        return String.format(Locale.US, "#%02x%02x%02x", (rr * 255).toInt(), (gg * 255).toInt(), (bb * 255).toInt())
    }

    private fun background(pt: Part?, theme: Map<String, String>): String? {
        val bg = pt?.root?.path("cSld", "bg") ?: return null
        bg.kid("bgPr")?.let { pr ->
            color(pr, theme)?.let { return it }
            pr.kid("blipFill")?.kid("blip")?.rel("embed")?.let { id ->
                p.image(pt.rels[id]?.takeIf { !it.external }?.target)?.let { return "url($it) center/cover no-repeat" }
            }
            pr.kid("gradFill")?.find("srgbClr")?.attr("val")?.let(::hex)?.let { return it }
        }
        bg.kid("bgRef")?.let { ref ->
            val c = ref.kids().firstOrNull() ?: return null
            val base = when (c.local) { "schemeClr" -> theme[c.attr("val")]; "srgbClr" -> hex(c.attr("val")); else -> null }
            return base
        }
        return null
    }

    private fun slide(path: String): String {
        val pt = part(path) ?: throw OfficeException("This presentation is damaged.")
        val layout = part(pt.rels.values.firstOrNull { it.type.endsWith("/slideLayout") }?.target)
        val master = part(layout?.rels?.values?.firstOrNull { it.type.endsWith("/slideMaster") }?.target)
        val theme = theme(master)
        val ctx = Ctx(pt, layout, master, theme)
        val bg = background(pt, theme) ?: background(layout, theme) ?: background(master, theme) ?: "#ffffff"
        val sb = StringBuilder()
        sb.append("<div class=\"slide\" style=\"aspect-ratio:").append(n(cx)).append('/').append(n(cy)).append(";background:").append(bg).append("\">")
        if (pt.root.attr("showMasterSp") != "0") {
            if (layout?.root?.attr("showMasterSp") != "0") master?.root?.path("cSld", "spTree")?.let { shapes(it, Tr(), Ctx(master, null, null, theme), sb, false) }
            layout?.root?.path("cSld", "spTree")?.let { shapes(it, Tr(), Ctx(layout, null, master, theme), sb, false) }
        }
        pt.root.path("cSld", "spTree")?.let { shapes(it, Tr(), ctx, sb, true) }
        sb.append("</div>")
        return sb.toString()
    }

    private fun shapes(tree: Element, tr: Tr, ctx: Ctx, sb: StringBuilder, placeholders: Boolean) {
        for (k in tree.kids()) when (k.local) {
            "sp" -> shape(k, tr, ctx, sb, placeholders)
            "pic" -> picture(k, tr, ctx, sb, placeholders)
            "cxnSp" -> line(k, tr, ctx, sb)
            "graphicFrame" -> frame(k, tr, ctx, sb, placeholders)
            "grpSp" -> {
                val x = k.kid("grpSpPr")?.kid("xfrm")
                val off = x?.kid("off")
                val ext = x?.kid("ext")
                val chOff = x?.kid("chOff")
                val chExt = x?.kid("chExt")
                val inner = if (off != null && ext != null && chOff != null && chExt != null) {
                    val ecx = ext.attr("cx")?.toDoubleOrNull() ?: 0.0
                    val ecy = ext.attr("cy")?.toDoubleOrNull() ?: 0.0
                    val ccx = chExt.attr("cx")?.toDoubleOrNull()?.takeIf { it > 0 } ?: ecx.coerceAtLeast(1.0)
                    val ccy = chExt.attr("cy")?.toDoubleOrNull()?.takeIf { it > 0 } ?: ecy.coerceAtLeast(1.0)
                    val sx = if (ccx == 0.0) 1.0 else ecx / ccx
                    val sy = if (ccy == 0.0) 1.0 else ecy / ccy
                    val ox = (off.attr("x")?.toDoubleOrNull() ?: 0.0) - (chOff.attr("x")?.toDoubleOrNull() ?: 0.0) * sx
                    val oy = (off.attr("y")?.toDoubleOrNull() ?: 0.0) - (chOff.attr("y")?.toDoubleOrNull() ?: 0.0) * sy
                    Tr(tr.sx * sx, tr.sx * ox + tr.tx, tr.sy * sy, tr.sy * oy + tr.ty)
                } else tr
                shapes(k, inner, ctx, sb, placeholders)
            }
            "AlternateContent" -> (k.kid("Fallback") ?: k.kid("Choice"))?.let { shapes(it, tr, ctx, sb, placeholders) }
        }
    }

    private fun place(box: Box) = buildString {
        append("left:").append(n(box.x / cx * 100)).append("%;top:").append(n(box.y / cy * 100)).append('%')
        append(";width:").append(n(box.w / cx * 100)).append("%;height:").append(n(box.h / cy * 100)).append('%')
        if (box.rot != 0.0) append(";transform:rotate(").append(n(box.rot)).append("deg)")
        append(';')
    }

    private fun phInfo(ph: Element, ctx: Ctx): Ph? {
        val type = ph.attr("type") ?: "body"
        val idx = ph.attr("idx")
        val alt = when (type) { "ctrTitle" -> "title"; "subTitle", "obj" -> "body"; else -> type }
        for (pt in listOfNotNull(ctx.layout, ctx.master)) {
            idx?.let { pt.phs["idx:$it"] }?.takeIf { it.box != null }?.let { return it }
            pt.phs["type:$type"]?.takeIf { it.box != null }?.let { return it }
            pt.phs["type:$alt"]?.takeIf { it.box != null }?.let { return it }
        }
        return null
    }

    private fun shape(sp: Element, tr: Tr, ctx: Ctx, sb: StringBuilder, placeholders: Boolean) {
        val ph = sp.path("nvSpPr", "nvPr", "ph")
        if (ph != null && !placeholders) return
        val type = ph?.let { it.attr("type") ?: "body" }
        if (type in setOf("dt", "ftr", "sldNum") && sp.find("t") == null) return
        val inherited = ph?.let { phInfo(it, ctx) }
        val box = box(sp.kid("spPr"))?.let(tr::map) ?: inherited?.box ?: return
        val spPr = sp.kid("spPr")
        val ownFill = spPr?.kids()?.any { it.local in setOf("noFill", "solidFill", "gradFill", "blipFill", "pattFill", "grpFill") } == true
        val fill = when {
            spPr?.kid("noFill") != null -> null
            ownFill -> color(spPr, ctx.theme) ?: spPr?.kid("gradFill")?.find("gs")?.let { color(it, ctx.theme) }
            else -> sp.path("style", "fillRef")?.takeIf { (it.int("idx") ?: 0) > 0 }?.let { color(it, ctx.theme) }
        }
        val ownLine = spPr?.kid("ln")
        val ln = when {
            ownLine?.kid("noFill") != null -> null
            ownLine?.kid("solidFill") != null -> color(ownLine, ctx.theme)
            else -> sp.path("style", "lnRef")?.takeIf { (it.int("idx") ?: 0) > 0 && ph == null }?.let { color(it, ctx.theme) }
        }
        val body = sp.kid("txBody")
        val hasText = body?.find("t")?.textContent?.isNotBlank() == true
        if (!hasText && fill == null && ln == null) return
        val geom = spPr?.kid("prstGeom")?.attr("prst")
        val bodyPr = body?.kid("bodyPr")
        val category = when (type) {
            "title", "ctrTitle" -> "title"
            "body", "obj", "subTitle" -> "body"
            else -> "other"
        }
        val anchor = bodyPr?.attr("anchor") ?: inherited?.anchor ?: if (category == "title") "ctr" else "t"
        sb.append("<div class=\"sp\" style=\"").append(place(box))
        if (fill != null) sb.append("background:").append(fill).append(';')
        if (ln != null) sb.append("border:1px solid ").append(ln).append(';')
        when (geom) {
            "ellipse" -> sb.append("border-radius:50%;")
            "roundRect" -> sb.append("border-radius:").append(n(minOf(box.w, box.h) / cx * 100 * 0.16)).append("cqw;")
        }
        val ins = { a: String, d: Double -> (bodyPr?.attr(a)?.toDoubleOrNull() ?: d) / cx * 100 }
        sb.append("padding:").append(n(ins("tIns", 45720.0))).append("cqw ").append(n(ins("rIns", 91440.0))).append("cqw ")
            .append(n(ins("bIns", 45720.0))).append("cqw ").append(n(ins("lIns", 91440.0))).append("cqw;")
        sb.append("justify-content:").append(when (anchor) { "ctr" -> "center"; "b" -> "flex-end"; else -> "flex-start" }).append(';')
        sb.append("\">")
        if (body != null) {
            val scale = (bodyPr?.kid("normAutofit")?.attr("fontScale")?.toDoubleOrNull() ?: 100000.0) / 100000.0
            val textColor = sp.path("style", "fontRef")?.let { color(it, ctx.theme) }
            paragraphs(body, category, ctx, scale, textColor, sb, bullets = type == "body" || type == "obj")
        }
        sb.append("</div>")
    }

    private fun paragraphs(body: Element, category: String, ctx: Ctx, scale: Double, color: String?, sb: StringBuilder, bullets: Boolean) {
        val d = textDefaults(ctx.master ?: ctx.part.takeIf { it.root.local == "sldMaster" }, ctx.theme)[category]
        for (para in body.kids("p")) {
            val pPr = para.kid("pPr")
            val lvl = (pPr?.int("lvl") ?: 0).coerceIn(0, 8)
            val defSize = d?.size?.get(lvl) ?: if (category == "title") 44.0 else 18.0
            val defColor = color ?: d?.color?.get(lvl)
            val text = StringBuilder()
            var firstSize: Double? = null
            for (r in para.kids()) when (r.local) {
                "r", "fld" -> {
                    val t = r.kid("t")?.textContent ?: continue
                    val rPr = r.kid("rPr")
                    val size = rPr?.attr("sz")?.toDoubleOrNull()?.div(100) ?: defSize
                    if (firstSize == null) firstSize = size
                    text.append("<span style=\"").append(runCss(rPr, size * scale, ctx.theme)).append("\">").append(esc(t)).append("</span>")
                }
                "br" -> text.append("<br>")
            }
            val endSize = para.kid("endParaRPr")?.attr("sz")?.toDoubleOrNull()?.div(100) ?: firstSize ?: defSize
            val hasText = text.isNotEmpty()
            sb.append("<p style=\"font-size:").append(n(endSize * scale * 100 / wpt)).append("cqw;")
            if (defColor != null) sb.append("color:").append(defColor).append(';')
            when (pPr?.attr("algn")) {
                "ctr" -> sb.append("text-align:center;")
                "r" -> sb.append("text-align:right;")
                "just" -> sb.append("text-align:justify;")
            }
            val bullet = hasText && pPr?.kid("buNone") == null &&
                (pPr?.kid("buChar") != null || pPr?.kid("buAutoNum") != null || (bullets && d?.bullet?.get(lvl) != false))
            if (lvl > 0 || bullet) sb.append("padding-left:").append(n(lvl * 3.0 + if (bullet) 2.2 else 0.0)).append("cqw;")
            if (bullet) sb.append("text-indent:-2.2cqw;")
            sb.append("\">")
            if (bullet) {
                val ch = pPr?.kid("buChar")?.attr("char")?.takeIf { it.isNotBlank() && it[0].code !in 0xE000..0xF8FF } ?: "•"
                sb.append("<span style=\"display:inline-block;width:2.2cqw;text-indent:0\">").append(esc(ch)).append("</span>")
            }
            if (hasText) sb.append(text) else sb.append("&#8203;")
            sb.append("</p>")
        }
    }

    private fun runCss(rPr: Element?, size: Double, theme: Map<String, String>): String {
        val sb = StringBuilder()
        sb.append("font-size:").append(n(size * 100 / wpt)).append("cqw;")
        if (rPr == null) return sb.toString()
        if (rPr.attr("b") == "1" || rPr.attr("b") == "true") sb.append("font-weight:700;")
        if (rPr.attr("i") == "1" || rPr.attr("i") == "true") sb.append("font-style:italic;")
        val u = rPr.attr("u")?.takeIf { it != "none" }
        val strike = rPr.attr("strike")?.takeIf { it != "noStrike" }
        if (u != null || strike != null) sb.append("text-decoration:").append(if (u != null) "underline " else "").append(if (strike != null) "line-through" else "").append(';')
        color(rPr, theme)?.let { sb.append("color:").append(it).append(';') }
        family(rPr.kid("latin")?.attr("typeface"))?.let { sb.append("font-family:").append(it).append(';') }
        return sb.toString()
    }

    private fun picture(pic: Element, tr: Tr, ctx: Ctx, sb: StringBuilder, placeholders: Boolean) {
        val ph = pic.path("nvPicPr", "nvPr", "ph")
        if (ph != null && !placeholders) return
        val box = box(pic.kid("spPr"))?.let(tr::map) ?: ph?.let { phInfo(it, ctx)?.box } ?: return
        val id = pic.path("blipFill", "blip")?.rel("embed") ?: return
        val src = p.image(ctx.part.rels[id]?.takeIf { !it.external }?.target) ?: return
        sb.append("<img class=\"pic\" alt=\"\" src=\"").append(src).append("\" style=\"").append(place(box)).append("\">")
    }

    private fun line(cxn: Element, tr: Tr, ctx: Ctx, sb: StringBuilder) {
        val box = box(cxn.kid("spPr"))?.let(tr::map) ?: return
        val c = color(cxn.kid("spPr")?.kid("ln"), ctx.theme) ?: color(cxn.path("style", "lnRef"), ctx.theme) ?: "#7f7f7f"
        val horizontal = box.h < box.w
        val b = if (horizontal) Box(box.x, box.y + box.h / 2, box.w, 0.0, box.rot) else Box(box.x + box.w / 2, box.y, 0.0, box.h, box.rot)
        sb.append("<div class=\"sp\" style=\"").append(place(b)).append(if (horizontal) "border-top" else "border-left").append(":max(1px,.12cqw) solid ").append(c).append("\"></div>")
    }

    private fun frame(f: Element, tr: Tr, ctx: Ctx, sb: StringBuilder, placeholders: Boolean) {
        val ph = f.path("nvGraphicFramePr", "nvPr", "ph")
        if (ph != null && !placeholders) return
        val box = box(f.kid("xfrm"))?.let(tr::map) ?: return
        val data = f.path("graphic", "graphicData") ?: return
        val uri = data.attr("uri") ?: ""
        val tbl = data.kid("tbl")
        if (tbl != null) {
            sb.append("<div class=\"sp\" style=\"").append(place(box)).append("height:auto\"><table>")
            for (tr2 in tbl.kids("tr")) {
                sb.append("<tr>")
                for (tc in tr2.kids("tc")) {
                    if (tc.attr("hMerge").on() || tc.attr("vMerge").on()) continue
                    sb.append("<td")
                    tc.int("gridSpan")?.takeIf { it > 1 }?.let { sb.append(" colspan=\"").append(it.coerceAtMost(64)).append('"') }
                    tc.int("rowSpan")?.takeIf { it > 1 }?.let { sb.append(" rowspan=\"").append(it.coerceAtMost(500)).append('"') }
                    color(tc.kid("tcPr"), ctx.theme)?.let { sb.append(" style=\"background:").append(it).append('"') }
                    sb.append('>')
                    tc.kid("txBody")?.let { paragraphs(it, "other", ctx, 1.0, null, sb, bullets = false) }
                    sb.append("</td>")
                }
                sb.append("</tr>")
            }
            sb.append("</table></div>")
        } else if ("chart" in uri || "diagram" in uri) {
            sb.append("<div class=\"sp chart\" style=\"").append(place(box)).append("\">").append(if ("chart" in uri) "Chart" else "Diagram").append("</div>")
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// OpenDocument (.odt, .ods, .odp)

private class Odf(private val p: Pkg) {
    private val content = p.xml("content.xml")
    private val styles = HashMap<String, String>()

    init {
        for (root in listOfNotNull(p.xmlOrNull("styles.xml"), content)) {
            for (holder in listOfNotNull(root.kid("styles"), root.kid("automatic-styles"))) {
                for (s in holder.kids("style")) {
                    val name = s.attr("name") ?: continue
                    styles[name] = css(s)
                }
            }
        }
    }

    private fun css(s: Element): String = buildString {
        s.kid("text-properties")?.let { t ->
            if (t.attr("font-weight") == "bold") append("font-weight:700;")
            if (t.attr("font-style") == "italic") append("font-style:italic;")
            t.attr("text-underline-style")?.takeIf { it != "none" }?.let { append("text-decoration:underline;") }
            hex(t.attr("color")?.removePrefix("#"))?.let { append("color:").append(it).append(';') }
            hex(t.attr("background-color")?.removePrefix("#"))?.let { append("background:").append(it).append(';') }
            t.attr("font-size")?.removeSuffix("pt")?.toDoubleOrNull()?.takeIf { it in 2.0..400.0 }?.let { append("font-size:").append(n(it)).append("pt;") }
        }
        s.kid("paragraph-properties")?.attr("text-align")?.let {
            when (it) { "center" -> append("text-align:center;"); "end", "right" -> append("text-align:right;"); "justify" -> append("text-align:justify;") }
        }
    }

    private fun styleOf(e: Element) = (e.attr("style-name") ?: e.attr("text-style-name"))?.let { styles[it] } ?: ""

    fun text(): String {
        val body = content.path("body", "text") ?: throw OfficeException("This document is empty.")
        val sb = StringBuilder("<div class=\"page\" style=\"font-size:12pt\">")
        blocks(body, sb, 0)
        sb.append("</div>")
        return sb.toString()
    }

    private fun blocks(e: Element, sb: StringBuilder, depth: Int) {
        for (k in e.kids()) when (k.local) {
            "h" -> {
                val l = (k.int("outline-level") ?: 1).coerceIn(1, 6)
                sb.append("<h").append(l).append(" style=\"").append(styleOf(k)).append("\">")
                inline(k, sb)
                sb.append("</h").append(l).append('>')
            }
            "p" -> {
                sb.append("<p style=\"").append(styleOf(k)).append("\">")
                inline(k, sb)
                sb.append("</p>")
            }
            "list" -> for (item in k.kids().filter { it.local == "list-item" || it.local == "list-header" }) {
                sb.append("<div class=\"li\" style=\"margin-left:").append(n(0.3 + depth * 1.5)).append("em\"><span class=\"m\">").append(listOf("•", "◦", "▪")[depth % 3]).append("</span><div style=\"flex:1\">")
                blocks(item, sb, depth + 1)
                sb.append("</div></div>")
            }
            "table" -> {
                sb.append("<table>")
                rows(k).forEach { row ->
                    sb.append("<tr>")
                    for (c in row.kids()) {
                        if (c.local != "table-cell") continue
                        sb.append("<td")
                        c.int("number-columns-spanned")?.takeIf { it > 1 }?.let { sb.append(" colspan=\"").append(it.coerceAtMost(64)).append('"') }
                        c.int("number-rows-spanned")?.takeIf { it > 1 }?.let { sb.append(" rowspan=\"").append(it.coerceAtMost(500)).append('"') }
                        sb.append('>')
                        blocks(c, sb, depth)
                        sb.append("</td>")
                    }
                    sb.append("</tr>")
                }
                sb.append("</table>")
            }
            "section", "index-body", "table-of-content", "alphabetical-index", "illustration-index", "object-index", "user-index", "bibliography" -> blocks(k, sb, depth)
            "frame" -> frameImage(k)?.let { sb.append("<p>").append(it).append("</p>") }
        }
    }

    private fun rows(table: Element): Sequence<Element> = table.kids().flatMap {
        when (it.local) {
            "table-row" -> sequenceOf(it)
            "table-header-rows", "table-rows", "table-row-group" -> rows(it)
            else -> emptySequence()
        }
    }

    private fun frameImage(frame: Element): String? {
        val img = frame.kid("image") ?: return null
        val href = img.attributes.let { a -> (0 until a.length).map { a.item(it) }.firstOrNull { it.local == "href" }?.nodeValue } ?: return null
        if (href.contains(':')) return null
        val src = p.image(Pkg.resolve("", href)) ?: return null
        return "<img alt=\"\" src=\"$src\">"
    }

    private fun inline(e: Element, sb: StringBuilder) {
        var nd = e.firstChild
        while (nd != null) {
            when {
                nd.nodeType == Node.TEXT_NODE || nd.nodeType == Node.CDATA_SECTION_NODE -> sb.append(esc(nd.nodeValue ?: ""))
                nd is Element -> when (nd.local) {
                    "span", "a" -> {
                        val css = styleOf(nd)
                        sb.append("<span").append(if (nd.local == "a") " class=\"link\"" else "").append(if (css.isNotEmpty()) " style=\"$css\"" else "").append('>')
                        inline(nd, sb)
                        sb.append("</span>")
                    }
                    "s" -> sb.append(" ".repeat((nd.int("c") ?: 1).coerceIn(1, 200)))
                    "tab" -> sb.append('\t')
                    "line-break" -> sb.append("<br>")
                    "frame" -> frameImage(nd)?.let { sb.append(it) }
                    "note", "annotation", "bookmark", "bookmark-start", "bookmark-end", "soft-page-break" -> Unit
                    else -> inline(nd, sb)
                }
            }
            nd = nd.nextSibling
        }
    }

    private fun plain(e: Element): String {
        val sb = StringBuilder()
        var first = true
        for (para in e.kids().filter { it.local == "p" || it.local == "h" }) {
            if (!first) sb.append('\n')
            first = false
            fun walk(x: Element) {
                var nd = x.firstChild
                while (nd != null) {
                    when {
                        nd.nodeType == Node.TEXT_NODE -> sb.append(nd.nodeValue)
                        nd is Element -> when (nd.local) {
                            "s" -> sb.append(" ".repeat((nd.int("c") ?: 1).coerceIn(1, 200)))
                            "tab" -> sb.append('\t')
                            "line-break" -> sb.append('\n')
                            "annotation", "note" -> Unit
                            else -> walk(nd)
                        }
                    }
                    nd = nd.nextSibling
                }
            }
            walk(para)
        }
        return sb.toString()
    }

    fun sheets(): List<Pair<String, Grid>> {
        val sheet = content.path("body", "spreadsheet") ?: throw OfficeException("This spreadsheet is empty.")
        return sheet.kids("table").map { t ->
            val g = Grid()
            var r = 0
            for (row in rows(t)) {
                if (r >= MAX_ROWS) { g.truncated = true; break }
                val repeat = (row.int("number-rows-repeated") ?: 1).coerceAtLeast(1)
                val cells = ArrayList<Pair<Element, Int>>()
                for (c in row.kids()) if (c.local == "table-cell" || c.local == "covered-table-cell") cells.add(c to (c.int("number-columns-repeated") ?: 1).coerceAtLeast(1))
                val empty = cells.all { (c, _) -> c.kids().none { it.local == "p" } }
                if (empty) { r += repeat; continue }
                for (i in 0 until minOf(repeat, MAX_ROWS - r)) {
                    var col = 0
                    for ((c, rep) in cells) {
                        val text = plain(c)
                        for (j in 0 until minOf(rep, MAX_COLS)) {
                            if (c.local == "table-cell") {
                                val type = c.attr("value-type")
                                g.put(r, col, GridCell(text, type in setOf("float", "percentage", "currency", "date", "time"), styleOf(c)))
                                if (j == 0 && i == 0) {
                                    val cs = c.int("number-columns-spanned") ?: 1
                                    val rs = c.int("number-rows-spanned") ?: 1
                                    if (cs > 1 || rs > 1) g.merge(r, col, r + rs - 1, col + cs - 1)
                                }
                            }
                            col++
                            if (col >= MAX_COLS) break
                        }
                        if (col >= MAX_COLS) break
                    }
                    r++
                }
            }
            (t.attr("name") ?: "Sheet") to g
        }.toList()
    }

    fun slides(): String {
        val pres = content.path("body", "presentation") ?: throw OfficeException("This presentation has no slides.")
        val layout = p.xmlOrNull("styles.xml")?.find("page-layout-properties")
        var w = length(layout?.attr("page-width")) ?: 28.0
        var h = length(layout?.attr("page-height")) ?: 15.75
        if (w <= 0 || h <= 0) { w = 28.0; h = 15.75 }
        val wpt = w / 2.54 * 72
        val pages = pres.kids("page").toList()
        if (pages.isEmpty()) throw OfficeException("This presentation has no slides.")
        val sb = StringBuilder()
        pages.forEachIndexed { i, page ->
            sb.append("<div class=\"slide\" style=\"aspect-ratio:").append(n(w)).append('/').append(n(h)).append(";background:#fff\">")
            for (f in page.kids()) {
                if (f.attr("placeholder") == "true") continue
                val x = length(f.attr("x")) ?: continue
                val y = length(f.attr("y")) ?: continue
                val fw = length(f.attr("width")) ?: continue
                val fh = length(f.attr("height")) ?: continue
                val place = "left:${n(x / w * 100)}%;top:${n(y / h * 100)}%;width:${n(fw / w * 100)}%;height:${n(fh / h * 100)}%;"
                frameImage(f)?.let { img ->
                    sb.append(img.replace("<img ", "<img class=\"pic\" style=\"$place\" "))
                    continue
                }
                val box = f.kid("text-box") ?: f
                val title = f.attr("class") == "title"
                val size = if (title) 36.0 else 20.0
                val paras = StringBuilder()
                fun walk(e: Element, depth: Int) {
                    for (k in e.kids()) when (k.local) {
                        "p", "h" -> {
                            val css = styleOf(k).replace(Regex("font-size:([0-9.]+)pt")) { m -> "font-size:" + n(m.groupValues[1].toDouble() * 100 / wpt) + "cqw" }
                            paras.append("<p style=\"font-size:").append(n(size * 100 / wpt)).append("cqw;").append(css).append("\">")
                            if (depth > 0) paras.append("• ")
                            val inner = StringBuilder()
                            inline(k, inner)
                            paras.append(inner.toString().replace(Regex("font-size:([0-9.]+)pt")) { m -> "font-size:" + n(m.groupValues[1].toDouble() * 100 / wpt) + "cqw" })
                            paras.append("</p>")
                        }
                        "list" -> k.kids().forEach { item -> walk(item, depth + 1) }
                        "list-item" -> walk(k, depth)
                    }
                }
                walk(box, 0)
                if (paras.isEmpty()) continue
                sb.append("<div class=\"sp\" style=\"").append(place).append("padding:.6cqw 1cqw;justify-content:").append(if (title) "center" else "flex-start").append("\">").append(paras).append("</div>")
            }
            sb.append("</div><div class=\"num\">").append(i + 1).append(" of ").append(pages.size).append("</div>")
        }
        return sb.toString()
    }

    /** "2.5cm", "10mm", "1in", "72pt" to centimetres. */
    private fun length(s: String?): Double? {
        val m = Regex("^(-?[0-9.]+)(cm|mm|in|pt|pc|px)?$").find(s?.trim() ?: return null) ?: return null
        val v = m.groupValues[1].toDoubleOrNull() ?: return null
        return when (m.groupValues[2]) {
            "mm" -> v / 10
            "in" -> v * 2.54
            "pt" -> v / 72 * 2.54
            "pc" -> v / 6 * 2.54
            "px" -> v / 96 * 2.54
            else -> v
        }
    }
}
