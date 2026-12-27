package dev.nexus.desktop.data

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.ImageDecoder
import android.graphics.pdf.PdfRenderer
import android.media.ThumbnailUtils
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.util.LruCache
import android.util.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import dev.nexus.engine.FileEntry
import dev.nexus.engine.FileKind
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.Closeable
import java.io.File
import java.io.IOException
import kotlin.math.max
import kotlin.math.roundToInt

/** Decodes pictures at the size they are shown, off the main thread and a few at a time. */
class Thumbnails(private val context: Context) {
    private val workers = Dispatchers.IO.limitedParallelism(3)
    private val cache = object : LruCache<String, ImageBitmap>(48 * 1024 * 1024) {
        override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
    }

    fun supports(e: FileEntry) = when (e.kind) {
        FileKind.IMAGE -> !e.name.endsWith(".svg", true)
        FileKind.VIDEO -> !isDocument(e.path)
        else -> e.name.endsWith(".pdf", true)
    }

    /** Null when the file cannot be decoded; [px] is the longest side. */
    suspend fun load(e: FileEntry, px: Int): ImageBitmap? {
        if (!supports(e)) return null
        val key = "${e.path}|${e.modifiedMs}|$px"
        return cache[key] ?: withContext(workers) {
            // Decoders throw many kinds of exceptions on damaged files; none of them matters here.
            runCatching { decode(e, px) }.getOrNull()?.asImageBitmap()?.also { cache.put(key, it) }
        }
    }

    private suspend fun decode(e: FileEntry, px: Int): Bitmap = when (e.kind) {
        FileKind.IMAGE -> image(e.path, px)
        FileKind.VIDEO -> ThumbnailUtils.createVideoThumbnail(File(e.path), Size(px, px), null)
        else -> PdfPages(context, e.path).use { it.render(0, px) }
    }

    private fun image(path: String, px: Int): Bitmap {
        val source = if (isDocument(path)) ImageDecoder.createSource(context.contentResolver, Uri.parse(path)) else ImageDecoder.createSource(File(path))
        return ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            val longest = max(info.size.width, info.size.height)
            if (longest > px) {
                val scale = px.toFloat() / longest
                decoder.setTargetSize((info.size.width * scale).roundToInt().coerceAtLeast(1), (info.size.height * scale).roundToInt().coerceAtLeast(1))
            }
        }
    }
}

/** Pages of one PDF. The platform renderer allows a single open page, hence the lock. */
class PdfPages(context: Context, path: String) : Closeable {
    private val file: ParcelFileDescriptor =
        (if (isDocument(path)) context.contentResolver.openFileDescriptor(Uri.parse(path), "r") else ParcelFileDescriptor.open(File(path), ParcelFileDescriptor.MODE_READ_ONLY))
            ?: throw IOException("Cannot open $path")
    private val renderer = try {
        PdfRenderer(file)
    } catch (e: Exception) {
        // Damaged or password-protected.
        file.close()
        throw e
    }
    private val lock = Mutex()
    private var closed = false

    val count = renderer.pageCount

    suspend fun render(index: Int, width: Int): Bitmap = lock.withLock {
        check(!closed)
        withContext(Dispatchers.IO) {
            renderer.openPage(index).use { page ->
                val height = (width.toFloat() * page.height / page.width).roundToInt().coerceIn(1, 8192)
                Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).also {
                    it.eraseColor(Color.WHITE)
                    page.render(it, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                }
            }
        }
    }

    override fun close() {
        // While a page is being drawn, closing would crash the native renderer.
        if (lock.tryLock()) {
            try {
                if (!closed) renderer.close()
                closed = true
            } finally {
                lock.unlock()
            }
        }
    }
}
