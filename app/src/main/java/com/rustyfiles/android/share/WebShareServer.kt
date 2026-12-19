package com.rustyfiles.android.share

import com.rustyfiles.android.data.FileRepository
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.Closeable
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.BindException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URLDecoder
import java.net.URLEncoder
import java.security.SecureRandom
import java.util.Collections
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.zip.Deflater
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import kotlin.concurrent.thread

/**
 * Sharing with a browser, for a device without rustyfiles (a Mac or PC with nothing installed, another phone): it opens this
 * phone's address in Safari, Chrome or any browser, downloads the shared files (one by one, or all as one zip) and can send
 * files back to the phone, which land in [inbox].
 *
 * Only the shared [items] are reachable, and only under a random [key] in the address, so others on the same Wi-Fi can neither
 * guess the page nor reach any other file. Plain HTTP on the local network, like the "share over Wi-Fi" pages of other file
 * managers: the files are not encrypted on the way (Ferry's QUIC + TLS is, where the other side has rustyfiles).
 */
class WebShareServer(
    private val items: List<File>,
    private val inbox: File,
    bind: InetAddress,
    private val deviceName: String,
    private val onEvent: (Event) -> Unit = {},
    ports: IntRange = 8800..8809,
    val key: String = randomKey(),
) : Closeable {
    sealed interface Event {
        data class Downloaded(val name: String) : Event
        data class Received(val file: File) : Event
    }

    private val server: ServerSocket = bindFirst(bind, ports)
    val port: Int get() = server.localPort
    private val open: MutableSet<Socket> = Collections.newSetFromMap(ConcurrentHashMap())
    private val pool = Executors.newCachedThreadPool { r -> Thread(r, "web-share").apply { isDaemon = true } }
    private val naming = Any()

    init {
        thread(name = "web-share-accept", isDaemon = true) {
            while (!server.isClosed) {
                val s = try { server.accept() } catch (_: IOException) { break }
                open += s
                pool.execute {
                    try { s.use { handle(it) } } catch (_: Exception) {
                        // the browser went away mid-request: nothing to answer
                    } finally { open -= s }
                }
            }
        }
    }

    override fun close() {
        runCatching { server.close() }
        open.forEach { runCatching { it.close() } }
        pool.shutdownNow()
    }

    private class Request(val method: String, val path: String, val query: Map<String, String>, val headers: Map<String, String>, val body: InputStream)

    private fun handle(socket: Socket) {
        socket.soTimeout = 60_000
        val input = BufferedInputStream(socket.getInputStream(), 64 * 1024)
        val out = BufferedOutputStream(socket.getOutputStream(), 256 * 1024)
        val req = readRequest(input) ?: return
        try {
            route(req, out)
        } finally {
            out.flush()
        }
    }

    private fun route(req: Request, out: OutputStream) {
        val parts = req.path.split('/').filter { it.isNotEmpty() }
        if (parts.firstOrNull() != key) {
            text(out, 404, "Not found. Open the address shown on the phone, with its key.")
            return
        }
        val rest = parts.drop(1)
        when {
            req.method == "GET" && rest.isEmpty() -> html(out, page())
            req.method == "GET" && rest.size == 2 && rest[0] == "f" -> {
                val item = rest[1].toIntOrNull()?.let(items::getOrNull)
                if (item == null || !item.exists()) text(out, 404, "That file is no longer shared.") else download(out, item)
            }
            req.method == "GET" && rest == listOf("all") -> zip(out, items, "${zipStem()}.zip")
            req.method == "POST" && rest == listOf("up") -> receive(req, out)
            else -> text(out, 404, "Not found.")
        }
    }

    private fun readRequest(input: InputStream): Request? {
        val head = ByteArrayOutputStream()
        var last4 = 0
        while (true) {
            val b = input.read()
            if (b < 0) return null
            head.write(b)
            last4 = (last4 shl 8) or b
            if (last4 == 0x0D0A0D0A) break
            if (head.size() > 16 * 1024) return null
        }
        val lines = head.toString(Charsets.ISO_8859_1.name()).split("\r\n")
        val first = lines.first().split(' ')
        if (first.size < 2) return null
        val headers = lines.drop(1).mapNotNull { l ->
            val i = l.indexOf(':')
            if (i <= 0) null else l.substring(0, i).trim().lowercase() to l.substring(i + 1).trim()
        }.toMap()
        val target = first[1]
        val path = target.substringBefore('?')
        val query = target.substringAfter('?', "").split('&').filter { it.isNotEmpty() }.associate {
            decode(it.substringBefore('=')) to decode(it.substringAfter('=', ""))
        }
        return Request(first[0].uppercase(), decode(path), query, headers, input)
    }

    // ---- answers

    private fun head(out: OutputStream, status: Int, type: String, length: Long?, extra: List<String> = emptyList()) {
        val reason = when (status) {
            200 -> "OK"; 400 -> "Bad Request"; 404 -> "Not Found"; 411 -> "Length Required"; 507 -> "Insufficient Storage"
            else -> "Error"
        }
        val sb = StringBuilder("HTTP/1.1 $status $reason\r\nContent-Type: $type\r\nConnection: close\r\nCache-Control: no-store\r\n")
        sb.append("X-Content-Type-Options: nosniff\r\n")
        if (length != null) sb.append("Content-Length: $length\r\n")
        extra.forEach { sb.append(it).append("\r\n") }
        sb.append("\r\n")
        out.write(sb.toString().toByteArray(Charsets.UTF_8))
    }

    private fun text(out: OutputStream, status: Int, message: String) {
        val bytes = message.toByteArray()
        head(out, status, "text/plain; charset=utf-8", bytes.size.toLong())
        out.write(bytes)
    }

    private fun html(out: OutputStream, page: String) {
        val bytes = page.toByteArray()
        head(out, 200, "text/html; charset=utf-8", bytes.size.toLong(), listOf("Content-Security-Policy: default-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'"))
        out.write(bytes)
    }

    private fun json(out: OutputStream, body: String) {
        val bytes = body.toByteArray()
        head(out, 200, "application/json", bytes.size.toLong())
        out.write(bytes)
    }

    private fun download(out: OutputStream, f: File) {
        if (f.isDirectory) return zip(out, listOf(f), "${f.name}.zip")
        head(out, 200, FileRepository.mimeOf(f.name), f.length(), listOf(disposition(f.name)))
        f.inputStream().use { it.copyTo(out, 256 * 1024) }
        out.flush()
        onEvent(Event.Downloaded(f.name))
    }

    /** Streamed as it is made (no length: the end of the connection ends it), stored fast: photos and videos don't shrink anyway. */
    private fun zip(out: OutputStream, roots: List<File>, name: String) {
        head(out, 200, "application/zip", null, listOf(disposition(name)))
        val zos = ZipOutputStream(out).apply { setLevel(Deflater.BEST_SPEED) }
        val used = HashSet<String>()
        fun unique(n: String): String {
            if (used.add(n)) return n
            var i = 2
            while (!used.add("$n ($i)")) i++
            return "$n ($i)"
        }
        for (root in roots.filter { it.exists() }) {
            val top = unique(root.name)
            if (root.isFile) {
                zos.putNextEntry(ZipEntry(top).apply { time = root.lastModified() })
                root.inputStream().use { it.copyTo(zos, 256 * 1024) }
                zos.closeEntry()
            } else {
                root.walkTopDown().forEach { f ->
                    val rel = f.relativeTo(root).invariantSeparatorsPath
                    val entry = if (rel.isEmpty()) "$top/" else if (f.isDirectory) "$top/$rel/" else "$top/$rel"
                    zos.putNextEntry(ZipEntry(entry).apply { time = f.lastModified() })
                    if (f.isFile) f.inputStream().use { it.copyTo(zos, 256 * 1024) }
                    zos.closeEntry()
                }
            }
        }
        zos.finish()
        zos.flush()
        onEvent(Event.Downloaded(name))
    }

    /** A file the browser sends: the body is the file, its name in `?name=`. Written aside first, so a cut upload leaves nothing. */
    private fun receive(req: Request, out: OutputStream) {
        val length = req.headers["content-length"]?.toLongOrNull()
        if (length == null || length < 0) return text(out, 411, "The file's size is missing.")
        inbox.mkdirs()
        if (inbox.usableSpace in 1 until length + 50L * 1024 * 1024) return text(out, 507, "The phone doesn't have room for this file.")
        val name = safeName(req.query["name"].orEmpty())
        val part = File(inbox, ".${System.nanoTime()}.part")
        try {
            part.outputStream().buffered(256 * 1024).use { w ->
                val buf = ByteArray(256 * 1024)
                var left = length
                while (left > 0) {
                    val n = req.body.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
                    if (n < 0) throw IOException("cut short")
                    w.write(buf, 0, n)
                    left -= n
                }
            }
            val target = synchronized(naming) {
                FileRepository.freeName(inbox, name).also { if (!part.renameTo(it)) throw IOException("could not be saved") }
            }
            onEvent(Event.Received(target))
            json(out, """{"name":${quote(target.name)}}""")
        } catch (e: IOException) {
            part.delete()
            runCatching { text(out, 400, "The file could not be received: ${e.message}") }
        }
    }

    private fun zipStem() = if (items.size == 1) items[0].name else "${deviceName.ifBlank { "rustyfiles" }} – ${items.size} items"

    // ---- the page

    private fun page(): String {
        val total = items.sumOf { if (it.isFile) it.length() else it.walkTopDown().filter(File::isFile).sumOf(File::length) }
        val rows = items.mapIndexed { i, f ->
            val ext = if (f.isDirectory) "\uD83D\uDCC1" else f.name.substringAfterLast('.', "").take(4).ifEmpty { "file" }
            val size = if (f.isDirectory) "Folder · downloads as zip" else human(f.length())
            """<a class="row" href="/$key/f/$i" download><span class="ic${if (f.isDirectory) " dir" else ""}">${esc(ext)}</span><span class="tx"><b>${esc(f.name)}</b><small>$size</small></span><span class="dl">↓</span></a>"""
        }.joinToString("\n")
        val all = if (items.size > 1) """<a class="btn" href="/$key/all" download>Download All (${items.size} items, zip)</a>""" else ""
        // receive only: nothing to download, the page is just the drop zone
        val list = if (items.isEmpty()) "" else "<div class=\"card\">\n$rows\n</div>\n<h2>Send to this phone</h2>"
        return PAGE
            .replace("{{device}}", esc(deviceName.ifBlank { "Android phone" }))
            .replace("{{summary}}", if (items.isEmpty()) "Ready to receive: drop files below to send them to this phone." else "${items.size} item${if (items.size == 1) "" else "s"} · ${human(total)}")
            .replace("{{all}}", all)
            .replace("{{list}}", list)
            .replace("{{key}}", key)
            .replace("{{brand}}", com.rustyfiles.android.SHARE_NAME)
            .replace("{{inbox}}", esc("${inbox.parentFile?.name ?: "Download"}/${inbox.name}"))
    }

    companion object {
        private val random = SecureRandom()
        private const val ALPHABET = "abcdefghjkmnpqrstuvwxyz23456789"

        fun randomKey(): String = (1..6).map { ALPHABET[random.nextInt(ALPHABET.length)] }.joinToString("")

        private fun bindFirst(bind: InetAddress, ports: IntRange): ServerSocket {
            for (p in ports + 0) {
                val s = ServerSocket()
                try {
                    s.reuseAddress = true
                    s.bind(InetSocketAddress(bind, p), 50)
                    return s
                } catch (e: BindException) {
                    s.close()
                }
            }
            throw IOException("No free port")
        }

        /** A name the browser gives is only a name: no folders, no `..`, nothing a file system refuses. */
        fun safeName(raw: String): String {
            val base = raw.substringAfterLast('/').substringAfterLast('\\')
            val clean = base.map { if (it < ' ' || it in "\"*:<>?|") '_' else it }.joinToString("").trim().trim('.').trim()
            return clean.take(200).ifEmpty { "upload" }
        }

        private fun decode(s: String): String = runCatching { URLDecoder.decode(s, "UTF-8") }.getOrDefault(s)

        private fun disposition(name: String): String {
            val ascii = name.map { if (it.code in 32..126 && it != '"' && it != '\\') it else '_' }.joinToString("")
            val utf8 = URLEncoder.encode(name, "UTF-8").replace("+", "%20")
            return "Content-Disposition: attachment; filename=\"$ascii\"; filename*=UTF-8''$utf8"
        }

        private fun esc(s: String) = s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace("\"", "&quot;").replace("'", "&#39;")

        private fun quote(s: String) = buildString {
            append('"')
            s.forEach { ch -> if (ch == '"' || ch == '\\') append('\\').append(ch) else if (ch < ' ') append("\\u%04x".format(ch.code)) else append(ch) }
            append('"')
        }

        fun human(b: Long): String = when {
            b < 1024 -> "$b B"
            b < 1024L * 1024 -> "%.0f KB".format(b / 1024.0)
            b < 1024L * 1024 * 1024 -> "%.1f MB".format(b / 1024.0 / 1024)
            else -> "%.2f GB".format(b / 1024.0 / 1024 / 1024)
        }

        private val PAGE = """
<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{{device}} · rustyfiles</title>
<style>
:root{--bg:#f2f2f7;--card:#fff;--label:#000;--sec:#6e6e73;--sep:#e5e5ea;--tint:#007aff;--fill:#e9e9ee}
@media (prefers-color-scheme:dark){:root{--bg:#000;--card:#1c1c1e;--label:#fff;--sec:#98989f;--sep:#38383a;--fill:#2c2c2e;--tint:#0a84ff}}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--label);font:17px/1.35 -apple-system,BlinkMacSystemFont,"SF Pro Text","Segoe UI",Roboto,sans-serif;-webkit-font-smoothing:antialiased}
main{max-width:680px;margin:0 auto;padding:40px 20px 60px}
.brand{color:var(--tint);font-weight:600;font-size:15px;letter-spacing:.2px}
h1{font-size:34px;line-height:1.1;margin:6px 0 4px;font-weight:700;letter-spacing:-.4px}
.sub{color:var(--sec);margin:0 0 22px}
h2{font-size:13px;font-weight:400;text-transform:uppercase;color:var(--sec);margin:28px 16px 8px;letter-spacing:.3px}
.card{background:var(--card);border-radius:26px;overflow:hidden}
.row{display:flex;align-items:center;gap:12px;padding:10px 16px;color:inherit;text-decoration:none;border-bottom:.5px solid var(--sep)}
.row:last-child{border-bottom:0}.row:active{background:var(--fill)}
.ic{flex:none;width:40px;height:40px;border-radius:9px;background:linear-gradient(135deg,#5ac8fa,#007aff);color:#fff;font-size:11px;font-weight:700;text-transform:uppercase;display:flex;align-items:center;justify-content:center}
.ic.dir{background:linear-gradient(135deg,#64d2ff,#0a84ff);font-size:20px}
.tx{flex:1;min-width:0;display:flex;flex-direction:column}.tx b{font-weight:400;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.tx small{color:var(--sec);font-size:13px}
.dl{flex:none;width:30px;height:30px;border-radius:15px;background:var(--fill);color:var(--tint);display:flex;align-items:center;justify-content:center;font-weight:700}
.btn{display:block;text-align:center;background:var(--tint);color:#fff;text-decoration:none;font-weight:600;padding:15px;border-radius:999px;box-shadow:inset 0 1px 0 rgba(255,255,255,.45),0 6px 18px rgba(0,122,255,.25);margin:0 0 14px;border:0;width:100%;font-size:17px;cursor:pointer}
.drop{display:block;border:2px dashed var(--sep);border-radius:26px;padding:28px 16px;text-align:center;color:var(--sec);background:var(--card);cursor:pointer}
.drop.on{border-color:var(--tint);color:var(--tint)}
.drop b{display:block;color:var(--label);font-size:17px;margin-bottom:4px}
.up{display:flex;justify-content:space-between;gap:12px;padding:10px 16px;border-bottom:.5px solid var(--sep);font-size:15px}
.up span:first-child{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.up .st{color:var(--sec);flex:none}.up .ok{color:#34c759}.up .err{color:#ff3b30}
#ups:empty{display:none}
footer{color:var(--sec);font-size:13px;text-align:center;margin-top:28px}
input[type=file]{display:none}
</style></head>
<body><main>
<div class="brand">rustyfiles · {{brand}}</div>
<h1>{{device}}</h1>
<p class="sub">{{summary}}</p>
{{all}}
{{list}}
<label class="drop" id="drop"><b>Drop files here</b>or click to choose. They go to the phone's {{inbox}} folder.<input id="pick" type="file" multiple></label>
<div class="card" id="ups" style="margin-top:10px"></div>
<footer>Keep the share open on the phone until you're done. Both devices must be on the same Wi-Fi.</footer>
</main>
<script>
const drop=document.getElementById('drop'),pick=document.getElementById('pick'),ups=document.getElementById('ups');
let queue=Promise.resolve();
function add(files){for(const f of files){const row=document.createElement('div');row.className='up';row.innerHTML='<span></span><span class="st">Waiting…</span>';row.firstChild.textContent=f.name;ups.appendChild(row);queue=queue.then(()=>send(f,row.lastChild));}}
function send(f,st){return new Promise(done=>{const x=new XMLHttpRequest();x.open('POST','/{{key}}/up?name='+encodeURIComponent(f.name));
x.upload.onprogress=e=>{if(e.lengthComputable)st.textContent=Math.floor(e.loaded*100/e.total)+'%'};
x.onload=()=>{if(x.status==200){st.textContent='Sent ✓';st.className='st ok'}else{st.textContent=x.responseText||'Failed';st.className='st err'}done()};
x.onerror=()=>{st.textContent='Failed: is the phone still sharing?';st.className='st err';done()};x.send(f);});}
pick.onchange=()=>{add(pick.files);pick.value=''};
['dragenter','dragover'].forEach(t=>drop.addEventListener(t,e=>{e.preventDefault();drop.classList.add('on')}));
['dragleave','drop'].forEach(t=>drop.addEventListener(t,e=>{e.preventDefault();drop.classList.remove('on')}));
drop.addEventListener('drop',e=>add(e.dataTransfer.files));
document.addEventListener('dragover',e=>e.preventDefault());document.addEventListener('drop',e=>e.preventDefault());
</script>
</body></html>
""".trimIndent()
    }
}
