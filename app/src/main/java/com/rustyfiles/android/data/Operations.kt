package com.rustyfiles.android.data

import com.rustyfiles.android.core.ArchiveFormat
import com.rustyfiles.android.core.ProgressListener
import com.rustyfiles.android.core.RustyCore
import com.rustyfiles.android.core.RustyException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.concurrent.atomic.AtomicLong
import kotlin.coroutines.coroutineContext

data class Operation(
    val id: Long,
    val title: String,
    val done: Long = 0,
    val total: Long = 0,
    val current: String = "",
    val finished: Boolean = false,
    val error: String? = null,
) {
    val fraction: Float get() = if (total > 0) (done.toFloat() / total).coerceIn(0f, 1f) else 0f
}

/** A message for the user: a toast-like banner. `folder`: where the result is, to go there. */
data class Notice(val text: String, val folder: String? = null, val isError: Boolean = false)

/**
 * Copy, move, delete, compress and extract run here, off the interface, each with its progress and its Cancel.
 * The screens watch [operations] and refresh their folder when [changed] says it changed.
 */
object Operations {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val ids = AtomicLong(1)
    private val jobs = mutableMapOf<Long, Job>()

    private val _operations = MutableStateFlow<List<Operation>>(emptyList())
    val operations: StateFlow<List<Operation>> = _operations

    private val _changed = MutableSharedFlow<String>(extraBufferCapacity = 16)
    val changed: SharedFlow<String> = _changed

    private val _notices = MutableSharedFlow<Notice>(extraBufferCapacity = 8)
    val notices: SharedFlow<Notice> = _notices

    fun notify(n: Notice) {
        _notices.tryEmit(n)
    }

    fun cancel(id: Long) {
        jobs[id]?.cancel()
    }

    private fun update(id: Long, f: (Operation) -> Operation) {
        _operations.update { list -> list.map { if (it.id == id) f(it) else it } }
    }

    private fun start(title: String, touched: List<String>, work: suspend (Long) -> String?) {
        val id = ids.getAndIncrement()
        _operations.update { it + Operation(id, title) }
        val job = scope.launch {
            var err: String? = null
            var folder: String? = null
            try {
                folder = work(id)
            } catch (e: kotlinx.coroutines.CancellationException) {
                err = "Cancelled"
            } catch (e: RustyException) {
                err = if (e.code == RustyException.CANCELLED) "Cancelled" else e.message
            } catch (e: Exception) {
                err = e.message ?: e.javaClass.simpleName
            }
            update(id) { it.copy(finished = true, error = err, done = it.total) }
            touched.forEach { _changed.tryEmit(it) }
            folder?.let { _changed.tryEmit(it) }
            if (err == null) notify(Notice("$title — done", folder)) else if (err != "Cancelled") notify(Notice(err, isError = true))
            delay(if (err == null) 1500 else 4000)
            _operations.update { list -> list.filterNot { it.id == id } }
            synchronized(jobs) { jobs.remove(id) }
        }
        synchronized(jobs) { jobs[id] = job }
    }

    private fun listener(id: Long, job: () -> Job?) = object : ProgressListener {
        override fun onProgress(done: Long, total: Long, current: String) {
            update(id) { it.copy(done = done, total = total, current = current.substringAfterLast('/')) }
        }
        override fun isCancelled(): Boolean = job()?.isActive == false
    }

    fun copy(sources: List<File>, destDir: File, move: Boolean) {
        val verb = if (move) "Moving" else "Copying"
        val title = "$verb ${if (sources.size == 1) "“${sources[0].name}”" else "${sources.size} items"}"
        start(title, sources.mapNotNull { it.parent } + destDir.absolutePath) { id ->
            for (s in sources) {
                if (destDir.absolutePath == s.absolutePath || destDir.absolutePath.startsWith(s.absolutePath + "/")) {
                    throw IOException("A folder can't be put inside itself.")
                }
            }
            if (move) {
                // same volume: a rename, instant
                val left = mutableListOf<File>()
                for (s in sources) {
                    if (s.parentFile?.absolutePath == destDir.absolutePath) continue
                    val target = FileRepository.freeName(destDir, s.name)
                    if (!s.renameTo(target)) left += s
                }
                if (left.isEmpty()) return@start destDir.absolutePath
                copyAll(id, left, destDir)
                left.forEach { deleteTree(it) }
            } else {
                copyAll(id, sources, destDir)
            }
            destDir.absolutePath
        }
    }

    private suspend fun copyAll(id: Long, sources: List<File>, destDir: File) {
        val (total, _) = FileRepository.measure(sources)
        update(id) { it.copy(total = total) }
        var done = 0L
        val buf = ByteArray(1 shl 20)
        suspend fun copyOne(src: File, dst: File) {
            coroutineContext.ensureActive()
            if (src.isDirectory) {
                if (!dst.exists() && !dst.mkdirs()) throw IOException("Could not create “${dst.name}”.")
                src.listFiles()?.forEach { copyOne(it, File(dst, it.name)) }
                dst.setLastModified(src.lastModified())
                return
            }
            val part = File(dst.parentFile, dst.name + ".part")
            try {
                src.inputStream().use { input ->
                    part.outputStream().use { out ->
                        var lastUi = 0L
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            out.write(buf, 0, n)
                            done += n
                            val now = System.nanoTime()
                            if (now - lastUi > 80_000_000) {
                                lastUi = now
                                coroutineContext.ensureActive()
                                update(id) { it.copy(done = done, current = src.name) }
                            }
                        }
                        out.fd.sync()
                    }
                }
                if (!part.renameTo(dst)) throw IOException("Could not write “${dst.name}”.")
                dst.setLastModified(src.lastModified())
            } catch (e: Throwable) {
                part.delete()
                throw e
            }
        }
        for (s in sources) {
            val top = FileRepository.freeName(destDir, s.name)
            copyOne(s, top)
        }
        update(id) { it.copy(done = total) }
    }

    fun delete(files: List<File>) {
        val title = "Deleting ${if (files.size == 1) "“${files[0].name}”" else "${files.size} items"}"
        start(title, files.mapNotNull { it.parent }) { id ->
            update(id) { it.copy(total = files.size.toLong()) }
            files.forEachIndexed { i, f ->
                coroutineContext.ensureActive()
                if (!deleteTree(f)) throw IOException("“${f.name}” could not be deleted.")
                update(id) { it.copy(done = (i + 1).toLong(), current = f.name) }
            }
            null
        }
    }

    private fun deleteTree(f: File): Boolean =
        if (f.isDirectory && !java.nio.file.Files.isSymbolicLink(f.toPath())) f.deleteRecursively() else f.delete() || !f.exists()

    fun compress(sources: List<File>, dest: File, format: ArchiveFormat, level: Int, password: String?) {
        start("Compressing to “${dest.name}”", listOf(dest.parent ?: "")) { id ->
            val job = coroutineContext[Job]
            val json = RustyCore.compress(sources.map { it.absolutePath }.toTypedArray(), dest.absolutePath, format.code, level, password, listener(id) { job })
            File(JSONObject(json).getString("path")).parent
        }
    }

    /** Extracts `archive` (all, or the members in `only`) into `destDir`; `smart` makes a folder named after it when needed. */
    fun extract(archive: File, destDir: File, password: String?, only: List<String>?, smart: Boolean) {
        start("Extracting “${archive.name}”", listOf(destDir.absolutePath)) { id ->
            val job = coroutineContext[Job]
            val json = RustyCore.extract(archive.absolutePath, destDir.absolutePath, password, only?.toTypedArray(), smart, listener(id) { job })
            JSONObject(json).getString("folder")
        }
    }

    /** Extracts one member to the cache (for opening or previewing it) and returns the file. Blocking: call on IO. */
    suspend fun extractToCache(cacheDir: File, archive: File, member: String, password: String?): File {
        val dir = File(cacheDir, "open/" + Integer.toHexString((archive.absolutePath + "|" + member).hashCode()))
        val target = File(dir, member)
        if (target.isFile && target.lastModified() >= archive.lastModified()) return target
        dir.deleteRecursively()
        dir.mkdirs()
        val active = coroutineContext[Job]
        RustyCore.extract(archive.absolutePath, dir.absolutePath, password, arrayOf(member), false, object : ProgressListener {
            override fun onProgress(done: Long, total: Long, current: String) {}
            override fun isCancelled() = active?.isActive == false
        })
        if (!target.isFile) throw IOException("“${member.substringAfterLast('/')}” could not be read from the archive.")
        return target
    }

    val isBusy: Boolean get() = _operations.value.any { !it.finished }
}
