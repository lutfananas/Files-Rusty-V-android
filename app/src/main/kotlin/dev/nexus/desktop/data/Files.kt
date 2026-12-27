package dev.nexus.desktop.data

import android.content.Context
import android.content.Intent
import android.icu.text.Collator
import android.icu.text.RuleBasedCollator
import android.net.Uri
import android.os.Environment
import android.os.FileObserver
import android.os.StatFs
import android.os.storage.StorageManager
import android.os.storage.StorageVolume
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import dev.nexus.desktop.R
import dev.nexus.engine.Conflict
import dev.nexus.engine.Engine
import dev.nexus.engine.EngineError
import dev.nexus.engine.EngineException
import dev.nexus.engine.FileEntry
import dev.nexus.engine.FileKind
import dev.nexus.engine.ListOptions
import dev.nexus.engine.Progress
import dev.nexus.engine.SortKey
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

data class Place(
    val name: String,
    /** Null while the user has not granted access to this drive yet. */
    val path: String?,
    val removable: Boolean = false,
    val totalBytes: Long = 0,
    val freeBytes: Long = 0,
    /** Opens the system's permission page for this drive. */
    val grant: Intent? = null,
)

fun isDocument(path: String) = path.startsWith("content://")

/**
 * One interface over two kinds of storage. Real paths go to the Rust engine. USB drives that Android
 * does not expose as paths are reached through the Storage Access Framework.
 */
class FilesRepository(private val context: Context, private val scope: CoroutineScope, private val engine: Engine) {
    private val storage = context.getSystemService(StorageManager::class.java)
    private val resolver = context.contentResolver
    private val changeEvents = MutableSharedFlow<Unit>(extraBufferCapacity = 1)
    private val placesState = MutableStateFlow<List<Place>>(emptyList())

    /** Fires after every operation done through this class. */
    val changes: SharedFlow<Unit> = changeEvents
    val places: StateFlow<List<Place>> = placesState

    val home: String = Environment.getExternalStorageDirectory().path
    val hasFullAccess get() = Environment.isExternalStorageManager()

    init {
        storage.registerStorageVolumeCallback(
            context.mainExecutor,
            object : StorageManager.StorageVolumeCallback() {
                override fun onStateChanged(volume: StorageVolume) = refreshPlaces()
            },
        )
        refreshPlaces()
    }

    fun refreshPlaces() {
        scope.launch { placesState.value = withContext(Dispatchers.IO) { readPlaces() } }
    }

    private fun readPlaces(): List<Place> = storage.storageVolumes
        .filter { it.state == Environment.MEDIA_MOUNTED || it.state == Environment.MEDIA_MOUNTED_READ_ONLY }
        .map { v ->
            val dir = v.directory?.takeIf { v.isPrimary || it.canRead() }
            val stat = dir?.let { runCatching { StatFs(it.path) }.getOrNull() }
            Place(
                name = if (v.isPrimary) context.getString(R.string.internal_storage) else v.getDescription(context),
                path = dir?.path ?: grantedTree(v),
                removable = v.isRemovable,
                totalBytes = stat?.totalBytes ?: 0,
                freeBytes = stat?.availableBytes ?: 0,
                grant = v.createOpenDocumentTreeIntent(),
            )
        }

    private fun grantedTree(v: StorageVolume): String? {
        val uuid = v.uuid ?: return null
        return resolver.persistedUriPermissions
            .map { it.uri }
            .find { it.authority == EXTERNAL && DocumentsContract.isTreeUri(it) && DocumentsContract.getTreeDocumentId(it) == "$uuid:" }
            ?.let { DocumentsContract.buildDocumentUriUsingTree(it, DocumentsContract.getTreeDocumentId(it)).toString() }
    }

    fun keepAccess(tree: Uri) {
        resolver.takePersistableUriPermission(
            tree,
            Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
        )
        refreshPlaces()
    }

    // region Navigation

    fun placeOf(path: String): Place? = places.value.filter { p -> p.path != null && isInside(path, p.path) }.maxByOrNull { it.path!!.length }

    private fun isInside(path: String, root: String) = when {
        path == root -> true
        isDocument(root) -> path.startsWith(root)
        else -> path.startsWith("$root/")
    }

    /** Folders from the drive down to [path], as (name, path). */
    fun breadcrumbs(path: String): List<Pair<String, String>> {
        val place = placeOf(path)
        val root = place?.path ?: if (isDocument(path)) path else "/"
        val crumbs = mutableListOf<Pair<String, String>>()
        var p: String? = path
        while (p != null && p != root) {
            crumbs += nameOf(p) to p
            p = parentOf(p)
        }
        crumbs += (place?.name ?: "/") to root
        return crumbs.reversed()
    }

    fun parentOf(path: String): String? {
        if (!isDocument(path)) return File(path).parent?.takeIf { path != "/" && places.value.none { p -> p.path == path } }
        val uri = Uri.parse(path)
        val id = DocumentsContract.getDocumentId(uri)
        if (id.endsWith(":")) return null
        val parent = if (id.contains('/')) id.substringBeforeLast('/') else id.substringBefore(':') + ":"
        return DocumentsContract.buildDocumentUriUsingTree(uri, parent).toString()
    }

    fun nameOf(path: String): String =
        if (isDocument(path)) DocumentsContract.getDocumentId(Uri.parse(path)).substringAfterLast('/').substringAfterLast(':')
        else path.substringAfterLast('/')

    // endregion

    suspend fun list(path: String, options: ListOptions): List<FileEntry> =
        if (isDocument(path)) sort(children(path), options) else engine.list(path, options)

    /** Reports changes made by other apps. Drives behind SAF offer no such signal. */
    fun watch(path: String): Flow<Unit> = if (isDocument(path)) emptyFlow() else callbackFlow {
        val mask = FileObserver.CREATE or FileObserver.DELETE or FileObserver.MOVED_FROM or FileObserver.MOVED_TO or FileObserver.CLOSE_WRITE
        val observer = object : FileObserver(File(path), mask) {
            override fun onEvent(event: Int, name: String?) {
                if (name?.startsWith(PARTIAL) != true) trySend(Unit)
            }
        }
        observer.startWatching()
        awaitClose { observer.stopWatching() }
    }

    suspend fun createDir(parent: String, name: String) = changing {
        if (isDocument(parent)) createDocument(parent, name, Document.MIME_TYPE_DIR) else engine.createDir(parent, name)
    }

    suspend fun createFile(parent: String, name: String) = changing {
        if (isDocument(parent)) createDocument(parent, name, BINARY) else engine.createFile(parent, name)
    }

    suspend fun rename(path: String, name: String) = changing {
        if (isDocument(path)) document { DocumentsContract.renameDocument(resolver, Uri.parse(path), name)?.toString() ?: path }
        else engine.rename(path, name)
    }

    suspend fun delete(entries: List<FileEntry>, report: (Progress) -> Unit) = changing {
        val (documents, local) = entries.partition { isDocument(it.path) }
        if (local.isNotEmpty()) engine.delete(local.map { it.path }, report)
        documents.forEachIndexed { i, e ->
            report(Progress(filesDone = i.toLong(), filesTotal = documents.size.toLong(), current = e.name))
            deleteDocument(e.path)
        }
    }

    suspend fun transfer(
        sources: List<FileEntry>,
        dest: String,
        move: Boolean,
        conflict: Conflict,
        report: (Progress) -> Unit,
    ) = changing {
        if (!isDocument(dest) && sources.none { isDocument(it.path) }) {
            val paths = sources.map { it.path }
            if (move) engine.move(paths, dest, conflict, report) else engine.copy(paths, dest, conflict, report)
            return@changing
        }
        if (sources.any { isInside(dest, it.path) }) {
            throw EngineException(EngineError.INVALID_INPUT, context.getString(R.string.error_into_itself))
        }
        val tally = Tally(report)
        sources.forEach { tally.expect(it) }
        for (source in sources) {
            if (move && parentOf(source.path) == dest) continue
            copyTree(source, dest, tally)
            // Only after the whole tree has arrived.
            if (move) if (isDocument(source.path)) deleteDocument(source.path) else engine.delete(listOf(source.path))
        }
    }

    suspend fun zip(sources: List<FileEntry>, dest: String, name: String, report: (Progress) -> Unit) =
        changing { engine.zip(sources.map { it.path }, dest, name, report) }

    suspend fun unzip(archive: String, dest: String, report: (Progress) -> Unit) = changing { engine.unzip(archive, dest, report) }

    private suspend fun open(path: String): InputStream = withContext(Dispatchers.IO) {
        if (isDocument(path)) resolver.openInputStream(Uri.parse(path)) ?: throw IOException("Cannot open $path") else FileInputStream(path)
    }

    private suspend fun <T> changing(block: suspend () -> T): T = try {
        block()
    } finally {
        // Also after a failure, which may have happened halfway.
        changeEvents.tryEmit(Unit)
    }

    // region Storage Access Framework

    private suspend fun <T> document(block: () -> T): T = withContext(Dispatchers.IO) {
        try {
            block()
        } catch (e: SecurityException) {
            throw EngineException(EngineError.PERMISSION_DENIED, e.message.orEmpty())
        } catch (e: IOException) {
            throw EngineException(EngineError.IO, e.message.orEmpty())
        } catch (e: IllegalArgumentException) {
            // This is how document providers report a drive that was unplugged.
            throw EngineException(EngineError.NOT_FOUND, e.message.orEmpty())
        } catch (e: IllegalStateException) {
            throw EngineException(EngineError.IO, e.message.orEmpty())
        }
    }

    private suspend fun children(path: String): List<FileEntry> = document {
        val uri = Uri.parse(path)
        val columns = arrayOf(
            Document.COLUMN_DOCUMENT_ID,
            Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE,
            Document.COLUMN_SIZE,
            Document.COLUMN_LAST_MODIFIED,
        )
        val query = DocumentsContract.buildChildDocumentsUriUsingTree(uri, DocumentsContract.getDocumentId(uri))
        resolver.query(query, columns, null, null, null)?.use { c ->
            buildList {
                while (c.moveToNext()) {
                    val name = c.getString(1) ?: continue
                    add(
                        FileEntry(
                            name = name,
                            path = DocumentsContract.buildDocumentUriUsingTree(uri, c.getString(0)).toString(),
                            kind = kindOf(c.getString(2).orEmpty()),
                            size = c.getLong(3),
                            modifiedMs = c.getLong(4),
                            hidden = name.startsWith('.'),
                        ),
                    )
                }
            }
        } ?: throw EngineException(EngineError.NOT_FOUND, path)
    }

    private fun kindOf(mime: String) = when {
        mime == Document.MIME_TYPE_DIR -> FileKind.FOLDER
        mime.startsWith("image/") -> FileKind.IMAGE
        mime.startsWith("video/") -> FileKind.VIDEO
        mime.startsWith("audio/") -> FileKind.AUDIO
        mime.startsWith("text/") || mime == "application/pdf" || "document" in mime -> FileKind.DOCUMENT
        "zip" in mime || "compressed" in mime || "tar" in mime -> FileKind.ARCHIVE
        mime == "application/vnd.android.package-archive" -> FileKind.APP
        else -> FileKind.OTHER
    }

    private suspend fun createDocument(parent: String, name: String, mime: String): String = document {
        DocumentsContract.createDocument(resolver, Uri.parse(parent), mime, name)?.toString() ?: throw IOException("Cannot create $name")
    }

    private suspend fun deleteDocument(path: String) {
        val ok = document { DocumentsContract.deleteDocument(resolver, Uri.parse(path)) }
        if (!ok) throw EngineException(EngineError.IO, path)
    }

    private inner class Tally(val report: (Progress) -> Unit) {
        var state = Progress()

        suspend fun expect(e: FileEntry) {
            if (e.isDir) {
                list(e.path, ListOptions(showHidden = true)).forEach { expect(it) }
            } else {
                state = state.copy(bytesTotal = state.bytesTotal + e.size, filesTotal = state.filesTotal + 1)
            }
        }

        fun advance(bytes: Int = 0, files: Int = 0, current: String = state.current) {
            state = state.copy(bytesDone = state.bytesDone + bytes, filesDone = state.filesDone + files, current = current)
            report(state)
        }
    }

    private suspend fun copyTree(source: FileEntry, dest: String, tally: Tally) {
        currentCoroutineContext().ensureActive()
        if (source.isDir) {
            val dir = if (isDocument(dest)) createDocument(dest, source.name, Document.MIME_TYPE_DIR) else freeName(dest, source.name).also { File(it).mkdir() }
            list(source.path, ListOptions(showHidden = true)).forEach { copyTree(it, dir, tally) }
            return
        }
        tally.advance(current = source.name)
        // Document providers add " (1)" by themselves when a name is taken.
        val target = if (isDocument(dest)) createDocument(dest, source.name, BINARY) else freeName(dest, source.name)
        try {
            open(source.path).use { input -> output(target).use { pump(input, it, tally) } }
        } catch (e: Throwable) {
            withContext(NonCancellable) {
                // The target was created a few lines above, so it holds nothing but the partial copy.
                runCatching { if (isDocument(target)) deleteDocument(target) else File(target).delete() }
            }
            throw if (e is IOException) EngineException(EngineError.IO, e.message.orEmpty()) else e
        }
        tally.advance(files = 1)
    }

    private suspend fun output(path: String): OutputStream = document {
        if (isDocument(path)) resolver.openOutputStream(Uri.parse(path), "w") ?: throw IOException("Cannot write $path") else FileOutputStream(path)
    }

    private suspend fun pump(input: InputStream, output: OutputStream, tally: Tally) = withContext(Dispatchers.IO) {
        val buffer = ByteArray(256 * 1024)
        while (true) {
            ensureActive()
            val n = input.read(buffer)
            if (n < 0) break
            output.write(buffer, 0, n)
            tally.advance(bytes = n)
        }
    }

    private fun freeName(dir: String, name: String): String {
        val stem = name.substringBeforeLast('.', name).ifEmpty { name }
        val ext = name.removePrefix(stem)
        return generateSequence(1) { it + 1 }.map { File(dir, if (it == 1) name else "$stem ($it)$ext") }.first { !it.exists() }.path
    }

    private fun sort(entries: List<FileEntry>, o: ListOptions): List<FileEntry> {
        val names = (Collator.getInstance() as RuleBasedCollator).apply { numericCollation = true }
        val primary: Comparator<FileEntry> = when (o.sort) {
            SortKey.NAME -> Comparator { _, _ -> 0 }
            SortKey.SIZE -> compareBy { it.size }
            SortKey.MODIFIED -> compareBy { it.modifiedMs }
            SortKey.KIND -> compareBy { it.name.substringAfterLast('.', "").lowercase() }
        }
        val order = primary.thenComparator { a, b -> names.compare(a.name, b.name) }
        return entries
            .filter { (o.showHidden || !it.hidden) && it.name.contains(o.filter.trim(), ignoreCase = true) }
            .sortedWith(compareByDescending<FileEntry> { it.isDir }.then(if (o.descending) order.reversed() else order))
    }

    // endregion

    private companion object {
        const val EXTERNAL = "com.android.externalstorage.documents"
        const val BINARY = "application/octet-stream"
        const val PARTIAL = ".nexus-partial"
    }
}
