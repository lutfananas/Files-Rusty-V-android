package com.rustyfiles.android.core

/**
 * rustyfiles' archive engine (crate rf-archive) through JNI: zip, 7z, rar, iso and the tar family open like folders.
 * Every call blocks on disk work: call it from Dispatchers.IO, never from the main thread.
 */
object RustyCore {
    init {
        System.loadLibrary("rf_android")
    }

    external fun version(): String
    external fun isArchive(path: String): Boolean

    /** @throws RustyException (code PASSWORD_REQUIRED for a 7z with encrypted names) */
    external fun needsPassword(path: String): Boolean

    /** JSON: {"entries":[{path,size,packed,dir,modified,encrypted}],"truncated":bool} */
    external fun listArchive(path: String, password: String?): String

    /** JSON: {files,dirs,bytes,renamed,skipped,folder}. `only`: archive paths to extract (a folder brings what is in it); null = all. */
    external fun extract(
        archive: String,
        dest: String,
        password: String?,
        only: Array<String>?,
        smart: Boolean,
        listener: ProgressListener?,
    ): String

    /** format: see [ArchiveFormat]. level 0..9. JSON: {path,files,dirs,bytes,archive_bytes} */
    external fun compress(
        sources: Array<String>,
        dest: String,
        format: Int,
        level: Int,
        password: String?,
        listener: ProgressListener?,
    ): String
}

enum class ArchiveFormat(val code: Int, val extension: String, val label: String, val encrypts: Boolean) {
    Zip(0, "zip", "ZIP", true),
    SevenZ(1, "7z", "7z", true),
    TarZst(2, "tar.zst", "tar.zst", false),
    Tar(3, "tar", "tar", false),
    TarGz(4, "tar.gz", "tar.gz", false),
}

/** Called on the thread that runs the native call. */
interface ProgressListener {
    fun onProgress(done: Long, total: Long, current: String)
    fun isCancelled(): Boolean
}

class RustyException(val code: Int, message: String) : Exception(message) {
    companion object {
        const val GENERIC = 0
        const val PASSWORD_REQUIRED = 1
        const val PASSWORD_WRONG = 2
        const val CANCELLED = 3
        const val UNSUPPORTED = 4
    }
}
