package com.rustyfiles.android.data

import com.rustyfiles.android.core.RustyCore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * An archive opened like a folder: its members as a tree of folders, built once from one listing.
 * Folders that only appear in member paths (zip often stores no entry for them) are made up, as rustyfiles does.
 */
class ArchiveTree(val archivePath: String, val password: String?, entries: List<FileItem>, val truncated: Boolean) {
    private val children = HashMap<String, MutableMap<String, FileItem>>()

    init {
        children[""] = linkedMapOf()
        for (e in entries) {
            val clean = e.path.trim('/').replace('\\', '/')
            if (clean.isEmpty()) continue
            val parts = clean.split('/')
            var parent = ""
            for (i in parts.indices) {
                val here = if (parent.isEmpty()) parts[i] else "$parent/${parts[i]}"
                val last = i == parts.lastIndex
                val map = children.getOrPut(parent) { linkedMapOf() }
                if (last) {
                    val item = e.copy(name = parts[i], path = here)
                    val prev = map[parts[i]]
                    // a real entry wins over a made-up folder
                    if (prev == null || (prev.isDir && prev.modified == 0L)) map[parts[i]] = item
                    if (e.isDir) children.getOrPut(here) { linkedMapOf() }
                } else {
                    if (map[parts[i]] == null) map[parts[i]] = FileItem(parts[i], here, true, 0, 0)
                    children.getOrPut(here) { linkedMapOf() }
                }
                parent = here
            }
        }
    }

    fun list(inside: String): List<FileItem> =
        children[inside.trim('/')]?.values?.map { if (it.isDir) it.copy(childCount = children[it.path]?.size ?: 0) else it } ?: emptyList()

    val fileCount: Int get() = children.values.sumOf { m -> m.values.count { !it.isDir } }
    val totalSize: Long get() = children.values.sumOf { m -> m.values.filter { !it.isDir }.sumOf { it.size } }
}

object ArchiveRepository {
    suspend fun open(path: String, password: String?): ArchiveTree = withContext(Dispatchers.IO) {
        val o = JSONObject(RustyCore.listArchive(path, password))
        val arr = o.getJSONArray("entries")
        val items = ArrayList<FileItem>(arr.length())
        for (i in 0 until arr.length()) {
            val e = arr.getJSONObject(i)
            val p = e.getString("path")
            items += FileItem(
                name = p.trimEnd('/').substringAfterLast('/'),
                path = p,
                isDir = e.getBoolean("dir"),
                size = e.getLong("size"),
                modified = e.getLong("modified"),
                encrypted = e.getBoolean("encrypted"),
            )
        }
        ArchiveTree(path, password, items, o.getBoolean("truncated"))
    }
}
