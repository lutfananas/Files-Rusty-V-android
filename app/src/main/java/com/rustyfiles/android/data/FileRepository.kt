package com.rustyfiles.android.data

import android.content.Context
import android.os.Environment
import android.os.storage.StorageManager
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import kotlin.coroutines.coroutineContext

data class StorageRoot(val name: String, val path: String, val removable: Boolean, val total: Long, val free: Long)

/** Everything that touches the disk runs on Dispatchers.IO: the interface never waits on it (rustyfiles' first rule). */
object FileRepository {

    fun roots(context: Context): List<StorageRoot> {
        val sm = context.getSystemService(StorageManager::class.java)
        val out = mutableListOf<StorageRoot>()
        for (v in sm.storageVolumes) {
            val dir = v.directory ?: continue
            if (!dir.canRead()) continue
            val name = if (v.isPrimary) "On My Phone" else v.getDescription(context) ?: dir.name
            out += StorageRoot(name, dir.absolutePath, v.isRemovable, dir.totalSpace, dir.usableSpace)
        }
        if (out.isEmpty()) {
            val d = Environment.getExternalStorageDirectory()
            out += StorageRoot("On My Phone", d.absolutePath, false, d.totalSpace, d.usableSpace)
        }
        return out
    }

    fun primaryRoot(): String = Environment.getExternalStorageDirectory().absolutePath

    suspend fun list(path: String, showHidden: Boolean): List<FileItem> = withContext(Dispatchers.IO) {
        val dir = File(path)
        val children = dir.listFiles() ?: throw IOException(
            if (!dir.exists()) "This folder no longer exists." else "This folder can't be opened. Allow access to all files in Settings."
        )
        children.asSequence()
            .filter { showHidden || !it.name.startsWith(".") }
            .map { f ->
                val isDir = f.isDirectory
                FileItem(
                    name = f.name,
                    path = f.absolutePath,
                    isDir = isDir,
                    size = if (isDir) 0 else f.length(),
                    modified = f.lastModified(),
                    childCount = if (isDir) (f.list()?.count { showHidden || !it.startsWith(".") } ?: 0) else -1,
                )
            }
            .toList()
    }

    /** Names under `root` that contain `query` (case ignored), streamed as found. */
    fun search(root: String, query: String, showHidden: Boolean): Flow<FileItem> = flow {
        val q = query.trim().lowercase()
        if (q.isEmpty()) return@flow
        val stack = ArrayDeque<File>().apply { add(File(root)) }
        var found = 0
        while (stack.isNotEmpty() && found < 2000) {
            coroutineContext.ensureActive()
            val dir = stack.removeLast()
            val kids = dir.listFiles() ?: continue
            for (f in kids) {
                if (!showHidden && f.name.startsWith(".")) continue
                val isDir = f.isDirectory
                if (f.name.lowercase().contains(q)) {
                    found++
                    emit(FileItem(f.name, f.absolutePath, isDir, if (isDir) 0 else f.length(), f.lastModified()))
                }
                if (isDir && !java.nio.file.Files.isSymbolicLink(f.toPath())) stack.add(f)
            }
        }
    }.flowOn(Dispatchers.IO)

    /** The most recently changed documents and media, newest first (MediaStore: no folder walk). */
    suspend fun recents(context: Context, limit: Int = 120): List<FileItem> = withContext(Dispatchers.IO) {
        val out = mutableListOf<FileItem>()
        val uri = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL)
        val proj = arrayOf(
            MediaStore.Files.FileColumns.DATA,
            MediaStore.Files.FileColumns.DISPLAY_NAME,
            MediaStore.Files.FileColumns.SIZE,
            MediaStore.Files.FileColumns.DATE_MODIFIED,
            MediaStore.Files.FileColumns.MIME_TYPE,
        )
        val sel = "${MediaStore.Files.FileColumns.MIME_TYPE} IS NOT NULL AND ${MediaStore.Files.FileColumns.SIZE} > 0"
        val args = android.os.Bundle().apply {
            putString(android.content.ContentResolver.QUERY_ARG_SQL_SELECTION, sel)
            putStringArray(android.content.ContentResolver.QUERY_ARG_SORT_COLUMNS, arrayOf(MediaStore.Files.FileColumns.DATE_MODIFIED))
            putInt(android.content.ContentResolver.QUERY_ARG_SORT_DIRECTION, android.content.ContentResolver.QUERY_SORT_DIRECTION_DESCENDING)
            putInt(android.content.ContentResolver.QUERY_ARG_LIMIT, limit * 2)
        }
        runCatching {
            context.contentResolver.query(uri, proj, args, null)?.use { c ->
                while (c.moveToNext() && out.size < limit) {
                    val path = c.getString(0) ?: continue
                    val name = c.getString(1) ?: File(path).name
                    if (name.startsWith(".")) continue
                    val f = File(path)
                    if (!f.isFile) continue
                    out += FileItem(name, path, false, c.getLong(2), c.getLong(3) * 1000)
                }
            }
        }
        out
    }

    fun mimeOf(name: String): String {
        val ext = name.substringAfterLast('.', "").lowercase()
        return MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: when (ext) {
            "apk" -> "application/vnd.android.package-archive"
            "7z" -> "application/x-7z-compressed"
            "rar" -> "application/vnd.rar"
            "zst" -> "application/zstd"
            "md", "log", "kt", "rs", "toml", "yaml", "yml" -> "text/plain"
            else -> "application/octet-stream"
        }
    }

    /** `name`, or `name (2).ext`, `name (3).ext`... : the first that is free in `dir` (nothing is ever replaced). */
    fun freeName(dir: File, name: String): File {
        var f = File(dir, name)
        if (!f.exists()) return f
        val dot = name.lastIndexOf('.').takeIf { it > 0 && !File(dir, name).isDirectory } ?: name.length
        val stem = name.substring(0, dot)
        val ext = name.substring(dot)
        var n = 2
        while (f.exists()) {
            f = File(dir, "$stem ($n)$ext")
            n++
        }
        return f
    }

    suspend fun createFolder(parent: String, name: String): File = withContext(Dispatchers.IO) {
        validName(name)
        val f = File(parent, name)
        if (f.exists()) throw IOException("“$name” already exists.")
        if (!f.mkdirs()) throw IOException("The folder could not be created.")
        f
    }

    suspend fun createFile(parent: String, name: String): File = withContext(Dispatchers.IO) {
        validName(name)
        val f = File(parent, name)
        if (f.exists()) throw IOException("“$name” already exists.")
        if (!f.createNewFile()) throw IOException("The file could not be created.")
        f
    }

    suspend fun rename(path: String, newName: String): File = withContext(Dispatchers.IO) {
        validName(newName)
        val src = File(path)
        val dst = File(src.parentFile, newName)
        if (dst.exists() && !dst.absolutePath.equals(src.absolutePath, ignoreCase = true)) throw IOException("“$newName” already exists.")
        if (!src.renameTo(dst)) throw IOException("“${src.name}” could not be renamed.")
        dst
    }

    fun validName(name: String) {
        if (name.isBlank() || name == "." || name == ".." || name.contains('/') || name.contains('\u0000')) {
            throw IOException("That name can't be used.")
        }
    }

    /** Total size and file count of files and folders (for Info and for copy progress). */
    fun measure(files: List<File>): Pair<Long, Int> {
        var bytes = 0L
        var count = 0
        val stack = ArrayDeque(files)
        while (stack.isNotEmpty()) {
            val f = stack.removeLast()
            if (f.isDirectory && !java.nio.file.Files.isSymbolicLink(f.toPath())) {
                f.listFiles()?.let { stack.addAll(it) }
            } else {
                bytes += f.length()
                count++
            }
        }
        return bytes to count
    }
}
