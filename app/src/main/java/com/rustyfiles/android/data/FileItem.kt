package com.rustyfiles.android.data

import java.io.File

/** One row of a folder or an archive. `path` is a file system path, or for an archive member its path inside the archive. */
data class FileItem(
    val name: String,
    val path: String,
    val isDir: Boolean,
    val size: Long,
    val modified: Long,
    val hidden: Boolean = name.startsWith("."),
    val childCount: Int = -1,
    val encrypted: Boolean = false,
) {
    val extension: String get() = if (isDir) "" else name.substringAfterLast('.', "").lowercase()
    val file: File get() = File(path)
    val kind: FileKind get() = if (isDir) FileKind.Folder else FileKind.of(name)
}

enum class FileKind { Folder, Image, Video, Audio, Document, Pdf, Archive, Code, Apk, Text, Other;
    companion object {
        private val image = setOf("jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "bmp", "avif", "svg", "jxl", "dng", "raw")
        private val video = setOf("mp4", "mkv", "mov", "webm", "avi", "3gp", "m4v", "ts", "wmv", "flv")
        private val audio = setOf("mp3", "flac", "wav", "ogg", "opus", "m4a", "aac", "wma", "mid", "amr")
        private val doc = setOf("doc", "docx", "odt", "rtf", "xls", "xlsx", "ods", "csv", "ppt", "pptx", "odp", "epub", "pages", "numbers", "key")
        private val code = setOf("kt", "java", "rs", "py", "js", "ts", "tsx", "jsx", "c", "h", "cpp", "hpp", "cs", "go", "rb", "php", "swift", "sh", "html", "css", "xml", "json", "yaml", "yml", "toml", "gradle", "sql", "lua", "dart")
        private val text = setOf("txt", "md", "log", "ini", "cfg", "conf", "srt", "properties", "nfo")
        private val archive = setOf("zip", "7z", "rar", "iso", "tar", "gz", "tgz", "xz", "txz", "zst", "tzst", "bz2", "tbz", "tbz2", "jar", "cbz", "cbr", "cb7", "cbt", "001", "nupkg", "vsix")

        fun of(name: String): FileKind {
            val ext = name.substringAfterLast('.', "").lowercase()
            return when {
                ext == "apk" || ext == "apks" || ext == "xapk" -> Apk
                ext == "pdf" -> Pdf
                ext in image -> Image
                ext in video -> Video
                ext in audio -> Audio
                ext in archive -> Archive
                ext in doc -> Document
                ext in code -> Code
                ext in text -> Text
                else -> Other
            }
        }
    }
}

enum class SortBy { Name, Date, Size, Kind }

data class SortOrder(val by: SortBy = SortBy.Name, val descending: Boolean = false, val foldersFirst: Boolean = true)
