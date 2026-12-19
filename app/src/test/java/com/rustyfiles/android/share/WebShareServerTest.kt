package com.rustyfiles.android.share

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.URI
import java.net.URLEncoder
import java.util.concurrent.CopyOnWriteArrayList
import java.util.zip.ZipInputStream

/** The browser share over real sockets on 127.0.0.1: what a Mac's Safari would do. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37])
class WebShareServerTest {
    @get:Rule val tmp = TemporaryFolder()
    private lateinit var shared: File
    private lateinit var inbox: File
    private lateinit var server: WebShareServer
    private val events = CopyOnWriteArrayList<WebShareServer.Event>()
    private lateinit var base: String

    @Before
    fun setUp() {
        shared = tmp.newFolder("shared")
        inbox = File(tmp.root, "inbox")
        File(shared, "photo.jpg").writeBytes(ByteArray(300_000) { (it % 251).toByte() })
        File(shared, "Album/a.txt").apply { parentFile!!.mkdirs(); writeText("alpha") }
        File(shared, "Album/sub/b.txt").apply { parentFile!!.mkdirs(); writeText("beta") }
        server = WebShareServer(
            listOf(File(shared, "photo.jpg"), File(shared, "Album")), inbox, InetAddress.getLoopbackAddress(), "Pixel <10>",
            onEvent = { events += it }, ports = 0..0,
        )
        base = "http://127.0.0.1:${server.port}"
    }

    @After
    fun tearDown() = server.close()

    private fun get(path: String): Pair<Int, ByteArray> {
        val c = URI("$base$path").toURL().openConnection() as HttpURLConnection
        val code = c.responseCode
        val body = (if (code < 400) c.inputStream else c.errorStream)?.use { it.readBytes() } ?: ByteArray(0)
        return code to body
    }

    private fun post(name: String, bytes: ByteArray, key: String = server.key): Pair<Int, String> {
        val c = URI("$base/$key/up?name=${URLEncoder.encode(name, "UTF-8")}").toURL().openConnection() as HttpURLConnection
        c.requestMethod = "POST"
        c.doOutput = true
        c.setFixedLengthStreamingMode(bytes.size)
        c.outputStream.use { it.write(bytes) }
        val code = c.responseCode
        return code to ((if (code < 400) c.inputStream else c.errorStream)?.use { String(it.readBytes()) } ?: "")
    }

    @Test
    fun pageNeedsTheKeyAndEscapesNames() {
        assertEquals(404, get("/").first)
        assertEquals(404, get("/wrongkey").first)
        val (code, body) = get("/${server.key}")
        assertEquals(200, code)
        val html = String(body)
        // kept for a look in a real browser
        File("build/outputs/roborazzi").apply { mkdirs() }.resolve("web-share-page.html").writeText(html)
        assertTrue(html.contains("Pixel &lt;10&gt;"))
        assertTrue(html.contains("rustyfiles · iShareXO"))
        assertTrue(html.contains("inbox folder") || html.contains("/inbox folder"))
        assertFalse(html.contains("Pixel <10>"))
        assertTrue(html.contains("/${server.key}/f/0"))
        assertTrue(html.contains("/${server.key}/all"))
        assertEquals(200, get("/${server.key}/").first)
    }

    @Test
    fun downloadsAFileByteForByte() {
        val (code, body) = get("/${server.key}/f/0")
        assertEquals(200, code)
        assertTrue(body.contentEquals(File(shared, "photo.jpg").readBytes()))
        assertEquals(404, get("/${server.key}/f/7").first)
        assertEquals(404, get("/${server.key}/f/../../etc/passwd").first)
        assertTrue(events.any { it is WebShareServer.Event.Downloaded && it.name == "photo.jpg" })
    }

    @Test
    fun folderAndAllComeAsZip() {
        fun entries(bytes: ByteArray): Map<String, ByteArray> {
            val out = LinkedHashMap<String, ByteArray>()
            ZipInputStream(bytes.inputStream()).use { z ->
                while (true) {
                    val e = z.nextEntry ?: break
                    out[e.name] = if (e.isDirectory) ByteArray(0) else z.readBytes()
                }
            }
            return out
        }
        val folder = entries(get("/${server.key}/f/1").second)
        assertEquals("alpha", String(folder["Album/a.txt"]!!))
        assertEquals("beta", String(folder["Album/sub/b.txt"]!!))
        val all = entries(get("/${server.key}/all").second)
        assertTrue(all["photo.jpg"]!!.contentEquals(File(shared, "photo.jpg").readBytes()))
        assertEquals("beta", String(all["Album/sub/b.txt"]!!))
    }

    @Test
    fun receivesFilesSafely() {
        val data = ByteArray(1_000_000) { (it * 7).toByte() }
        assertEquals(200, post("report.pdf", data).first)
        assertTrue(File(inbox, "report.pdf").readBytes().contentEquals(data))
        // same name again: kept, the new one beside it
        val (code, body) = post("report.pdf", byteArrayOf(1, 2, 3))
        assertEquals(200, code)
        assertTrue(body.contains("report (2).pdf"))
        // a name that tries to leave the inbox only keeps its last part
        assertEquals(200, post("../../evil.sh", byteArrayOf(9)).first)
        assertTrue(File(inbox, "evil.sh").exists())
        assertFalse(File(tmp.root, "evil.sh").exists())
        // without the key, nothing is written
        assertEquals(404, post("x.bin", byteArrayOf(1), key = "nope").first)
        assertFalse(File(inbox, "x.bin").exists())
        assertTrue(inbox.listFiles()!!.none { it.name.endsWith(".part") })
        assertEquals(3, events.count { it is WebShareServer.Event.Received })
    }

    @Test
    fun receiveOnlySharesNothing() {
        val only = WebShareServer(emptyList(), inbox, InetAddress.getLoopbackAddress(), "Pixel", ports = 0..0)
        try {
            val url = "http://127.0.0.1:${only.port}/${only.key}"
            val c = URI(url).toURL().openConnection() as HttpURLConnection
            val html = c.inputStream.use { String(it.readBytes()) }
            assertTrue(html.contains("Ready to receive"))
            assertTrue(html.contains("Drop files here"))
            assertFalse(html.contains("/${only.key}/f/"))
            assertFalse(html.contains("Download All"))
            assertEquals(404, (URI("$url/f/0").toURL().openConnection() as HttpURLConnection).responseCode)
            val up = URI("$url/up?name=from-mac.txt").toURL().openConnection() as HttpURLConnection
            up.requestMethod = "POST"; up.doOutput = true; up.setFixedLengthStreamingMode(5)
            up.outputStream.use { it.write("hello".toByteArray()) }
            assertEquals(200, up.responseCode)
            assertEquals("hello", File(inbox, "from-mac.txt").readText())
        } finally {
            only.close()
        }
    }

    @Test
    fun safeNames() {
        assertEquals("evil.sh", WebShareServer.safeName("../../evil.sh"))
        assertEquals("b.txt", WebShareServer.safeName("C:\\a\\b.txt"))
        assertEquals("a_b_.txt", WebShareServer.safeName("a:b?.txt"))
        assertEquals("upload", WebShareServer.safeName(".."))
        assertEquals("upload", WebShareServer.safeName(""))
        assertEquals("Özer's photo.jpg", WebShareServer.safeName("Özer's photo.jpg"))
    }
}
