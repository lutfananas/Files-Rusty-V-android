package com.rustyfiles.android.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File
import java.util.Locale
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/** The fixtures in resources/office were made with make_samples.py (python-docx, openpyxl, python-pptx, odfpy). */
class OfficeHtmlTest {
    private fun sample(name: String) = File(javaClass.classLoader!!.getResource("office/$name")!!.toURI())

    private fun render(name: String, locale: Locale = Locale.US): OfficeDoc {
        val doc = OfficeHtml.render(sample(name), dark = false, locale = locale)
        val out = File("build/outputs/office").apply { mkdirs() }
        doc.pages.forEachIndexed { i, p -> File(out, "${name.replace('.', '-')}-$i.html").writeText(p.html) }
        return doc
    }

    private fun String.noScripts() {
        assertFalse("raw script tag leaked", contains("<script", ignoreCase = true))
        assertFalse(contains("javascript:", ignoreCase = true))
    }

    @Test fun word() {
        val html = render("laporan.docx").pages.single().html
        html.noScripts()
        assertTrue(html.contains("<h1 class=\"title\""))
        assertTrue(html.contains("Laporan Kuartal III"))
        assertTrue(html.contains("font-weight:700;\">teks tebal"))
        assertTrue(html.contains("color:#c00000"))
        assertTrue(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"))
        assertTrue("bullets", html.contains("<span class=\"m\">•</span>"))
        assertTrue("numbers", html.contains("<span class=\"m\">1.</span>") && html.contains("<span class=\"m\">3.</span>"))
        assertTrue("merged cell", html.contains("colspan=\"2\""))
        assertTrue("picture", html.contains("src=\"data:image/png;base64,"))
        assertTrue(html.indexOf("Akhir dokumen") > html.indexOf("Rp18.000"))
    }

    @Test fun excel() {
        val doc = render("penjualan.xlsx")
        assertEquals(listOf("Penjualan", "Ringkas"), doc.pages.map { it.title })
        val html = doc.pages[0].html
        html.noScripts()
        assertTrue(html.contains(">2026-12-01<"))
        assertTrue("currency format", html.contains(">Rp25,001<"))
        assertTrue("thousands", html.contains(">18,000,000.00<"))
        assertTrue("percent", html.contains(">12.5%<"))
        assertTrue("escaped", html.contains("Teh &lt;b&gt;"))
        assertTrue("merge", html.contains("colspan=\"3\""))
        assertTrue("header fill", html.contains("background:#d9e1f2"))
        assertTrue("bold header", html.contains("font-weight:700"))
        val second = doc.pages[1].html
        assertTrue(second.contains(">1234567.891<"))
        assertTrue(second.contains(">TRUE<"))
        // Indonesian number style
        val id = OfficeHtml.render(sample("penjualan.xlsx"), locale = Locale.forLanguageTag("id-ID")).pages[0].html
        assertTrue(id.contains(">Rp25.001<"))
        assertTrue(id.contains(">18.000.000,00<"))
    }

    @Test fun powerpoint() {
        val html = render("rencana.pptx").pages.single().html
        html.noScripts()
        assertTrue(html.contains(Regex("aspect-ratio:1219\\d{4}/6858000")))
        assertEquals(3, Regex("class=\"slide\"").findAll(html).count())
        assertTrue(html.contains("Rencana 2027"))
        // the title has no position of its own: it comes from the layout
        val at = html.lastIndexOf("<div class=\"sp\" style=\"left:", html.indexOf("Rencana 2027"))
        val left = Regex("left:([0-9.]+)%;top:([0-9.]+)%").find(html, at)!!.groupValues
        assertTrue("title placed from the layout", left[1].toDouble() > 1 && left[2].toDouble() > 10)
        assertTrue("bullets in the body", html.contains(">•</span><span style=\"font-size:") )
        assertTrue("filled shape", html.contains("background:#0a84ff"))
        assertTrue("picture", html.contains("<img class=\"pic\""))
        assertTrue("table", html.contains("<table>") && html.contains(">Q2<"))
        assertTrue(html.contains("3 of 3"))
    }

    @Test fun openDocumentAndCsv() {
        val odt = render("catatan.odt").pages.single().html
        assertTrue(odt.contains("Dokumen ODT") && odt.contains("Butir satu"))
        val ods = render("data.ods")
        assertEquals("Data", ods.pages.single().title)
        assertTrue(ods.pages[0].html.contains("<td class=\"n\">2</td>"))
        val csv = render("kontak.csv").pages.single().html
        assertTrue("quoted separator", csv.contains(">Budi, S.<"))
        assertTrue("doubled quotes", csv.contains(">Bandung &quot;Kota Kembang&quot;<"))
        assertTrue(csv.contains("<td class=\"n\">30</td>"))
    }

    @Test fun damagedAndHostileFiles() {
        val dir = File("build/tmp/office-test").apply { mkdirs() }
        val notZip = File(dir, "fake.docx").apply { writeText("not a zip") }
        try {
            OfficeHtml.render(notZip)
            fail()
        } catch (e: OfficeException) {
            assertTrue(e.message!!.contains("damaged"))
        }
        // a doctype with an external entity must not be followed
        val secret = File(dir, "secret.txt").apply { writeText("TOP-SECRET") }
        val evil = File(dir, "evil.docx")
        ZipOutputStream(evil.outputStream()).use { z ->
            z.putNextEntry(ZipEntry("word/document.xml"))
            z.write(
                """<?xml version="1.0"?><!DOCTYPE d [<!ENTITY x SYSTEM "${secret.toURI()}">]>
                <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>&x;</w:t></w:r></w:p></w:body></w:document>""".toByteArray(),
            )
        }
        val result = runCatching { OfficeHtml.render(evil).pages.single().html }
        assertFalse(result.getOrNull()?.contains("TOP-SECRET") == true)
        // colours that aren't colours never reach the CSS
        val css = File(dir, "css.docx")
        ZipOutputStream(css.outputStream()).use { z ->
            z.putNextEntry(ZipEntry("word/document.xml"))
            z.write(
                """<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:rPr><w:color w:val="red;background:url(http://x)"/></w:rPr><w:t>hi</w:t></w:r></w:p></w:body></w:document>""".toByteArray(),
            )
        }
        val h = OfficeHtml.render(css).pages.single().html
        assertTrue(h.contains(">hi<"))
        assertFalse(h.contains("http://x"))
    }

    @Test fun canRender() {
        assertTrue(OfficeHtml.canRender("A.DOCX"))
        assertTrue(OfficeHtml.canRender("b.xlsx"))
        assertTrue(OfficeHtml.canRender("c.pptx"))
        assertFalse(OfficeHtml.canRender("old.doc"))
        assertFalse(OfficeHtml.canRender("old.ppt"))
    }
}
