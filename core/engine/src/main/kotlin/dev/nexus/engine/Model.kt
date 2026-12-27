package dev.nexus.engine

import kotlinx.serialization.Serializable

enum class FileKind { FOLDER, IMAGE, VIDEO, AUDIO, DOCUMENT, ARCHIVE, APP, CODE, OTHER }

enum class SortKey { NAME, SIZE, MODIFIED, KIND }

/** What to do when the target name is taken. */
enum class Conflict { RENAME, REPLACE, SKIP }

enum class EngineError { NOT_FOUND, PERMISSION_DENIED, ALREADY_EXISTS, INVALID_INPUT, NO_SPACE, CANCELLED, CORRUPT, IO }

class EngineException(val kind: EngineError, message: String) : Exception(message)

/** [path] is an absolute file path, or a `content://` document URI for storage reached through SAF. */
@Serializable
data class FileEntry(
    val name: String,
    val path: String,
    val kind: FileKind,
    val size: Long = 0,
    val modifiedMs: Long = 0,
    val hidden: Boolean = false,
) {
    val isDir get() = kind == FileKind.FOLDER
}

@Serializable
data class ListOptions(
    val sort: SortKey = SortKey.NAME,
    val descending: Boolean = false,
    val showHidden: Boolean = false,
    val filter: String = "",
)

@Serializable
data class Progress(
    val bytesDone: Long = 0,
    val bytesTotal: Long = 0,
    val filesDone: Long = 0,
    val filesTotal: Long = 0,
    val current: String = "",
) {
    /** Null while the total is still being counted. */
    val fraction: Float?
        get() = when {
            bytesTotal > 0 -> (bytesDone.toFloat() / bytesTotal).coerceIn(0f, 1f)
            filesTotal > 0 -> (filesDone.toFloat() / filesTotal).coerceIn(0f, 1f)
            else -> null
        }
}

@Serializable
data class TextPreview(val text: String, val truncated: Boolean)

@Serializable
data class KindTotal(val kind: FileKind, val files: Long, val bytes: Long)

@Serializable
data class StorageStats(
    val files: Long,
    val folders: Long,
    val bytes: Long,
    val byKind: List<KindTotal>,
    val largest: List<FileEntry>,
)

@Serializable
data class CpuCore(val currentKhz: Long, val maxKhz: Long)

@Serializable
data class SystemSnapshot(val cores: List<CpuCore>, val processCpuMs: Long)
